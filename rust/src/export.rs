//! Board export: PNG pictures, images for the clipboard and portable `.folio` bundles.
//!
//! A picture is the board at 100% zoom, always on Paper, painted in the board's own order:
//! Folio links under everything, then every item in stacking order (cards, shapes, arrows,
//! text and ink), then link labels on top. Geometry and colors come from the board's code, so
//! the two cannot drift: arrowheads from `shapes::heads`, link curves from `links::link_ctrl`,
//! `sample`, `wings` and `pill`, ink from `ink::raster_at`, and shape fills and label colors
//! from `shapes`, run under `theme::with(LIGHT)`. Text uses the app's fonts: glyphs are laid
//! out with egui and copied from its font atlas.
//!
//! The whole board exports from the library menu and the palette; the selection exports with
//! Ctrl+Shift+E and copies to the clipboard as an image with Ctrl+Shift+C (see clipboard.rs).
//!
//! A bundle is one JSON file with the board and every image embedded as base64 PNG.
//! Local paths never leave the machine: item folders are cleared on export and set to the
//! new project's folder on import.
use super::*;
use base64::Engine;
use eframe::egui::text::{LayoutJob, LayoutSection, TextFormat, TextWrapping};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};

pub const FORMAT: &str = "folio-bundle";
pub const BUNDLE_VERSION: u32 = 1;
/// Export pixels per board unit before size limits apply.
const SCALE: f32 = 2.;
const MAX_SIDE: f32 = 8000.;
/// Pixel budgets: a saved PNG, and the smaller clipboard image (it is held three times over:
/// pixels, PNG and bitmap).
const MAX_PIXELS: f32 = 40e6;
const CLIP_PIXELS: f32 = 16e6;
/// Paper kept around the exported items, in board units.
const MARGIN: f32 = 56.;
/// Exports are always printed on Paper, whichever theme the app shows.
const P: theme::Theme = LIGHT;
/// Terminal screen text and its dimmed lines (terminal panes are dark in both themes).
const SCREEN_TEXT: Color32 = Color32::from_rgb(214, 222, 206);
const SCREEN_MUTED: Color32 = Color32::from_rgb(150, 156, 146);
/// Paper dot grid, slightly stronger than on screen so it survives scaling.
const DOT: Color32 = Color32::from_rgb(214, 205, 177);

/// A file name stem without characters Windows rejects.
pub fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() {
        "Folio board".into()
    } else {
        s
    }
}

fn skia(c: Color32) -> tiny_skia::Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    tiny_skia::Color::from_rgba8(r, g, b, a)
}
fn paint(c: Color32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(skia(c));
    p.anti_alias = true;
    p
}
/// Rounded rectangle with per-corner radii (nw, ne, se, sw).
fn rounded(r: Rect, rad: [f32; 4]) -> Option<tiny_skia::Path> {
    let lim = (r.width() / 2.).min(r.height() / 2.);
    let [nw, ne, se, sw] = rad.map(|v| v.min(lim).max(0.));
    let k = 0.447_715; // 1 - 0.552285, cubic arc approximation
    let mut pb = PathBuilder::new();
    pb.move_to(r.min.x + nw, r.min.y);
    pb.line_to(r.max.x - ne, r.min.y);
    pb.cubic_to(r.max.x - ne * k, r.min.y, r.max.x, r.min.y + ne * k, r.max.x, r.min.y + ne);
    pb.line_to(r.max.x, r.max.y - se);
    pb.cubic_to(r.max.x, r.max.y - se * k, r.max.x - se * k, r.max.y, r.max.x - se, r.max.y);
    pb.line_to(r.min.x + sw, r.max.y);
    pb.cubic_to(r.min.x + sw * k, r.max.y, r.min.x, r.max.y - sw * k, r.min.x, r.max.y - sw);
    pb.line_to(r.min.x, r.min.y + nw);
    pb.cubic_to(r.min.x, r.min.y + nw * k, r.min.x + nw * k, r.min.y, r.min.x + nw, r.min.y);
    pb.close();
    pb.finish()
}
fn oval(r: Rect) -> Option<tiny_skia::Path> {
    PathBuilder::from_oval(tiny_skia::Rect::from_ltrb(r.min.x, r.min.y, r.max.x, r.max.y)?)
}
fn fill_path(pix: &mut Pixmap, path: Option<tiny_skia::Path>, c: Color32) {
    if let Some(path) = path {
        pix.fill_path(&path, &paint(c), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
}
/// Strokes `path` centered on its outline.
fn stroke_path(pix: &mut Pixmap, path: Option<tiny_skia::Path>, width: f32, c: Color32) {
    if let Some(path) = path {
        let pen = tiny_skia::Stroke { width, ..Default::default() };
        pix.stroke_path(&path, &paint(c), &pen, Transform::identity(), None);
    }
}
fn fill(pix: &mut Pixmap, r: Rect, rad: [f32; 4], c: Color32) {
    fill_path(pix, rounded(r, rad), c);
}
/// A hairline edge drawn inside `r`, like egui's `StrokeKind::Inside`.
fn outline(pix: &mut Pixmap, r: Rect, rad: f32, width: f32, c: Color32) {
    stroke_path(pix, rounded(r.shrink(width / 2.), [rad; 4]), width, c);
}
/// An open polyline with round caps and joins (the board's line ends are round dots).
fn polyline(pix: &mut Pixmap, pts: &[Pos2], width: f32, c: Color32) {
    let mut pb = PathBuilder::new();
    let Some(first) = pts.first() else { return };
    pb.move_to(first.x, first.y);
    if pts.len() == 1 {
        pb.line_to(first.x + 0.1, first.y);
    }
    for p in &pts[1..] {
        pb.line_to(p.x, p.y);
    }
    if let Some(path) = pb.finish() {
        let pen = tiny_skia::Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pix.stroke_path(&path, &paint(c), &pen, Transform::identity(), None);
    }
}
fn circle(pix: &mut Pixmap, c: Pos2, r: f32, col: Color32) {
    fill_path(pix, PathBuilder::from_circle(c.x, c.y, r), col);
}
/// Blends `c` at `alpha` over an opaque pixel.
fn blend(px: &mut PremultipliedColorU8, c: Color32, alpha: f32) {
    let a = alpha.clamp(0., 1.);
    let mix = |d: u8, s: u8| (s as f32 * a + d as f32 * (1. - a)).round() as u8;
    let (r, g, b) = (mix(px.red(), c.r()), mix(px.green(), c.g()), mix(px.blue(), c.b()));
    if let Some(v) = PremultipliedColorU8::from_rgba(r, g, b, 255) {
        *px = v;
    }
}

/// Lays text out with egui and copies glyph coverage from the font atlas. Sizes are pixels.
struct Text<'a> {
    ctx: &'a Context,
    ppp: f32,
}
impl Text<'_> {
    /// `s` at `size`, wrapped at `wrap` (infinite: only at line breaks) and cut with an
    /// ellipsis after `rows` rows.
    fn layout(&self, s: &str, family: FontFamily, size: f32, wrap: f32, rows: usize) -> Arc<Galley> {
        let job = LayoutJob {
            text: s.to_owned(),
            sections: vec![LayoutSection {
                leading_space: 0.,
                byte_range: 0..s.len(),
                format: TextFormat::simple(FontId::new(size.max(1.) / self.ppp, family), Color32::WHITE),
            }],
            wrap: TextWrapping {
                max_width: wrap.max(4.) / self.ppp,
                max_rows: rows,
                break_anywhere: false,
                overflow_character: Some('…'),
            },
            ..Default::default()
        };
        self.ctx.fonts(|f| f.layout_job(job))
    }
    /// Size of laid out text in pixels.
    fn size(&self, g: &Galley) -> Vec2 {
        g.size() * self.ppp
    }
    /// Paints `g` in `color` with its top-left at `at`, inside `clip`.
    fn paint(&self, pix: &mut Pixmap, g: &Galley, at: Pos2, color: Color32, clip: Rect) {
        let atlas = self.ctx.fonts(|f| f.texture_atlas());
        let atlas = atlas.lock();
        let img = atlas.image();
        let aw = img.size[0];
        let (w, h) = (pix.width() as i32, pix.height() as i32);
        let clip = clip.intersect(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32)));
        let data = pix.pixels_mut();
        for row in &g.rows {
            for gl in &row.glyphs {
                let uv = gl.uv_rect;
                if uv.is_nothing() {
                    continue;
                }
                let lt = (gl.pos.to_vec2() + uv.offset) * self.ppp;
                let x0 = (at.x + lt.x).round() as i32;
                let y0 = (at.y + lt.y).round() as i32;
                for ty in uv.min[1]..uv.max[1] {
                    let y = y0 + (ty - uv.min[1]) as i32;
                    if (y as f32) < clip.min.y || (y as f32) >= clip.max.y {
                        continue;
                    }
                    for tx in uv.min[0]..uv.max[0] {
                        let x = x0 + (tx - uv.min[0]) as i32;
                        if (x as f32) < clip.min.x || (x as f32) >= clip.max.x {
                            continue;
                        }
                        let cov = img.pixels[ty as usize * aw + tx as usize];
                        if cov > 0. {
                            // Same coverage gamma egui uses when uploading the atlas.
                            let a = cov.powf(0.55) * color.a() as f32 / 255.;
                            blend(&mut data[(y * w + x) as usize], color, a);
                        }
                    }
                }
            }
        }
    }
    /// Draws `s` with its top-left at `at`, or centered vertically on `at.y` with `center`.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        pix: &mut Pixmap,
        s: &str,
        family: FontFamily,
        size: f32,
        color: Color32,
        at: Pos2,
        wrap: f32,
        rows: usize,
        clip: Rect,
        center: bool,
    ) {
        if s.is_empty() || size < 2. || wrap < 4. {
            return;
        }
        let g = self.layout(s, family, size, wrap, rows);
        let at = if center { at - vec2(0., self.size(&g).y / 2.) } else { at };
        self.paint(pix, &g, at, color, clip);
    }
}

/// Lucide codepoint for an icon name.
fn glyph(name: &str) -> Option<char> {
    static MAP: OnceLock<HashMap<String, u32>> = OnceLock::new();
    let map = MAP.get_or_init(|| serde_json::from_str(include_str!("../assets/codepoints.json")).unwrap_or_default());
    map.get(name).and_then(|&c| char::from_u32(c))
}

/// Renders a whole board to a pixmap. `images` is the folder with `<id>.png` assets and
/// `screens` the visible text of live terminals.
pub fn render(
    ctx: &Context,
    items: &[Item],
    links: &[(u64, u64)],
    images: &Path,
    screens: &HashMap<u64, String>,
) -> Result<Pixmap, String> {
    render_with(ctx, items, links, images, screens, None, MAX_PIXELS)
}

/// Renders the items in `only` (every item when None), the links between them and their
/// labels, in at most `pixels` pixels.
pub(crate) fn render_with(
    ctx: &Context,
    items: &[Item],
    links: &[(u64, u64)],
    images: &Path,
    screens: &HashMap<u64, String>,
    only: Option<&[u64]>,
    pixels: f32,
) -> Result<Pixmap, String> {
    let text = Text { ctx, ppp: ctx.pixels_per_point() };
    // The board's own painting helpers read the active theme: hold them on Paper.
    theme::with(LIGHT, || {
        let (items, links) = scene(ctx, items, links, only);
        if items.is_empty() {
            return Err(if only.is_some() { "Nothing selected to export" } else { "This board is empty" }.into());
        }
        let b = bounds(&text, &items, &links).expand(MARGIN);
        let s = SCALE
            .min(MAX_SIDE / b.width())
            .min(MAX_SIDE / b.height())
            .min((pixels / (b.width() * b.height())).sqrt())
            .max(0.05);
        let (w, h) = ((b.width() * s).ceil() as u32, (b.height() * s).ceil() as u32);
        let mut pix = Pixmap::new(w.max(1), h.max(1)).ok_or("Board too large to export")?;
        paper(&mut pix, b, s);
        let px = |p: Pos2| ((p - b.min) * s).to_pos2();
        let rects: HashMap<u64, Rect> = items
            .iter()
            .map(|o| (o.id, Rect::from_min_max(px(o.rect().min), px(o.rect().max))))
            .collect();
        // Frames behind everything (largest first), then links under the items, items in
        // stacking order and link labels on top: as on the board.
        let mut frames: Vec<&Item> = items.iter().filter(|o| o.kind == FRAME).collect();
        frames.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
        for o in frames {
            frame_box(&mut pix, &text, o, rects[&o.id], s);
        }
        for (a, c) in &links {
            link(&mut pix, &links::link_ctrl(rects[a], rects[c]), s);
        }
        for o in &items {
            let r = rects[&o.id];
            match o.kind {
                FRAME => {}
                DRAWING => ink::raster_at(&mut pix, o, s, r.min.to_vec2()),
                k if k >= RECT => shape(&mut pix, &text, o, r, s),
                _ => card(&mut pix, &text, o, r, s, images, screens),
            }
        }
        for &(a, c) in &links {
            if let Some(label) = links::label_of(&items, (a, c)).filter(|l| !l.trim().is_empty()) {
                link_label(&mut pix, &text, &links::link_ctrl(rects[&a], rects[&c]), label, s);
            }
        }
        Ok(pix)
    })
}

pub fn png(
    ctx: &Context,
    items: &[Item],
    links: &[(u64, u64)],
    images: &Path,
    screens: &HashMap<u64, String>,
) -> Result<Vec<u8>, String> {
    render(ctx, items, links, images, screens)?
        .encode_png()
        .map_err(|e| e.to_string())
}

/// The items to draw, with bound arrows settled on their items and text labels fitted to
/// their text (the board does both every frame), and the links with both ends among them.
fn scene(ctx: &Context, items: &[Item], links: &[(u64, u64)], only: Option<&[u64]>) -> (Vec<Item>, Vec<(u64, u64)>) {
    let mut all = items.to_vec();
    links::settle(&mut all);
    all.retain(|o| only.is_none_or(|ids| ids.contains(&o.id)));
    for o in all.iter_mut().filter(|o| o.kind == TEXT) {
        let fit = shapes::text_box(ctx, o);
        (o.w, o.h) = (fit.x, fit.y);
    }
    let ids: HashSet<u64> = all.iter().map(|o| o.id).collect();
    let mut kept: Vec<(u64, u64)> = vec![];
    for &(a, c) in links {
        if a != c && ids.contains(&a) && ids.contains(&c) && !kept.contains(&(a, c)) {
            kept.push((a, c));
        }
    }
    (all, kept)
}

/// The items' box grown by any arrow or link label that reaches past them (board units).
/// A frame: tinted surface, hairline border and its title just above the top-left corner.
fn frame_box(pix: &mut Pixmap, text: &Text, o: &Item, r: Rect, s: f32) {
    // The board paints the surface at 62% over the paper; exports are opaque.
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * 0.62).round() as u8;
    let tint = Color32::from_rgb(mix(P.paper.r(), P.surface.r()), mix(P.paper.g(), P.surface.g()), mix(P.paper.b(), P.surface.b()));
    fill(pix, r, [8. * s; 4], tint);
    outline(pix, r, 8. * s, s, P.line);
    let size = 13. * s;
    let at = pos2(r.left() + s, r.top() - 5. * s - size * 0.6);
    let clip = Rect::from_min_max(pos2(r.left(), r.top() - 5. * s - size * 1.6), pos2(r.right(), r.top()));
    text.draw(pix, &frame::frame_name(o), FontFamily::Name("bold".into()), size, P.muted, at, r.width(), 1, clip, true);
}
fn bounds(text: &Text, items: &[Item], links: &[(u64, u64)]) -> Rect {
    // Frame titles sit above the frame's top edge.
    let mut b = items.iter().fold(Rect::NOTHING, |b, o| {
        let r = o.rect();
        b.union(if o.kind == FRAME { Rect::from_min_max(r.min - vec2(0., 24.), r.max) } else { r })
    });
    for o in items.iter().filter(|o| o.kind == ARROW) {
        if let Some((chip, _)) = arrow_chip(text, o, o.rect(), 1.) {
            b = b.union(chip);
        }
    }
    let boxes: HashMap<u64, Rect> = items.iter().map(|o| (o.id, o.rect())).collect();
    for &(a, c) in links {
        if let Some(label) = links::label_of(items, (a, c)) {
            b = b.union(label_pill(text, &links::link_ctrl(boxes[&a], boxes[&c]), label, 1.).0);
        }
    }
    b
}

/// Paper and its dot grid, aligned with the board's. `b` is the exported box in board units.
fn paper(pix: &mut Pixmap, b: Rect, s: f32) {
    pix.fill(skia(P.paper));
    let gap = 23.;
    let mut gx = (b.min.x / gap).ceil() * gap;
    while gx < b.max.x {
        let mut gy = (b.min.y / gap).ceil() * gap;
        while gy < b.max.y {
            circle(pix, pos2((gx - b.min.x) * s, (gy - b.min.y) * s), 0.8 * s, DOT);
            gy += gap;
        }
        gx += gap;
    }
}

/// A Folio link along pixel control points, the way `links::paint_link` draws one at rest:
/// a 2-unit accent curve, a dot where it leaves and a chevron where it arrives.
fn link(pix: &mut Pixmap, c: &[Pos2; 4], s: f32) {
    let len = c[0].distance(c[1]) + c[1].distance(c[2]) + c[2].distance(c[3]);
    let w = 2. * s;
    polyline(pix, &links::sample(c, ((len / 7.) as usize).clamp(12, 128)), w, P.accent);
    circle(pix, c[0], 4. * s, P.accent);
    if let Some([a, b]) = links::wings(c, 10. * s, 6. * s) {
        polyline(pix, &[a, c[3], b], w, P.accent);
    }
}
/// The pill of a link label at the middle of the link, and its text (`links::paint_label`).
fn label_pill(text: &Text, c: &[Pos2; 4], label: &str, s: f32) -> (Rect, Arc<Galley>) {
    let size = links::label_size(1.) * s;
    let g = text.layout(label, FontFamily::Proportional, size, f32::INFINITY, 1);
    (links::pill(links::bezier(c, 0.5), text.size(&g), size), g)
}
fn link_label(pix: &mut Pixmap, text: &Text, c: &[Pos2; 4], label: &str, s: f32) {
    let (pill, g) = label_pill(text, c, label, s);
    let rad = pill.height().min(pill.width()) / 2.;
    fill(pix, pill, [rad; 4], P.surface);
    stroke_path(pix, rounded(pill, [rad; 4]), s, fade(P.accent, 0.55));
    text.paint(pix, &g, pill.center() - text.size(&g) * 0.5, P.ink, pill);
}

/// The label chip of an arrow drawn in `r` (the arrow's box, `s` pixels per unit) and its text.
fn arrow_chip(text: &Text, o: &Item, r: Rect, s: f32) -> Option<(Rect, Arc<Galley>)> {
    if o.body.trim().is_empty() {
        return None;
    }
    let mid = r.min + (links::path_mid(&o.path()) - o.rect().min) * s;
    let g = text.layout(&o.body, FontFamily::Proportional, shapes::text_size(o) * s, 240. * s, usize::MAX);
    Some((Rect::from_center_size(mid, text.size(&g) + vec2(12., 6.) * s), g))
}

/// A rectangle, ellipse, arrow or text label in pixel rect `r`, as `shapes::paint` draws it.
fn shape(pix: &mut Pixmap, text: &Text, o: &Item, r: Rect, s: f32) {
    let col = ink::ink(o.pen);
    let outline_w = shapes::outline_width(o.pen);
    let w = (outline_w * s).max(0.6);
    match o.kind {
        RECT => {
            let rad = (10. * s).min(r.width() * 0.25).min(r.height() * 0.25).clamp(0., 255.).floor();
            if let Some(f) = shapes::fill_color(o) {
                fill(pix, r, [rad; 4], f);
            }
            stroke_path(pix, rounded(r, [rad; 4]), w, col);
        }
        ELLIPSE => {
            if let Some(f) = shapes::fill_color(o) {
                // Reach under the outline so no paper shows between fill and stroke edges.
                fill_path(pix, oval(r.expand(w * 0.3)), f);
            }
            stroke_path(pix, oval(r), w, col);
        }
        ARROW => {
            // Heads are measured in board units so they match the board at 100%.
            let path = o.path();
            let at = |q: Pos2| r.min + (q - o.rect().min) * s;
            polyline(pix, &path.iter().map(|q| at(*q)).collect::<Vec<_>>(), w, col);
            for head in shapes::heads(&path, outline_w, o.fill) {
                polyline(pix, &head.map(at), w, col);
            }
        }
        _ => {}
    }
    if o.body.trim().is_empty() {
        return;
    }
    let tc = shapes::label_color(o);
    let size = shapes::text_size(o) * s;
    let everywhere = Rect::EVERYTHING;
    match o.kind {
        TEXT => {
            let g = text.layout(&o.body, FontFamily::Proportional, size, f32::INFINITY, usize::MAX);
            text.paint(pix, &g, r.min + vec2(6., 4.) * s, tc, everywhere);
        }
        RECT | ELLIPSE => {
            let inner = if o.kind == ELLIPSE { r.shrink2(r.size() * 0.15) } else { r.shrink(10. * s) };
            let g = text.layout(&o.body, FontFamily::Proportional, size, inner.width().max(8.), usize::MAX);
            text.paint(pix, &g, r.center() - text.size(&g) * 0.5, tc, r);
        }
        ARROW => {
            if let Some((chip, g)) = arrow_chip(text, o, r, s) {
                fill(pix, chip, [(6. * s).floor(); 4], P.surface);
                text.paint(pix, &g, chip.center() - text.size(&g) * 0.5, tc, everywhere);
            }
        }
        _ => {}
    }
}

/// The card shadow (`theme::shadow(1)`: a few units down, blurred) as translucent layers that
/// fade out linearly across the blur, like egui's blurred rectangle.
fn shadow(pix: &mut Pixmap, r: Rect, rad: f32, s: f32) {
    const LAYERS: usize = 8;
    let sh = theme::shadow(1);
    let [cr, cg, cb, ca] = sh.color.to_srgba_unmultiplied();
    // Each layer adds an equal share, so the full stack reaches the shadow's own opacity.
    let a = 1. - (1. - ca as f32 / 255.).powf(1. / LAYERS as f32);
    let Some(color) = tiny_skia::Color::from_rgba(cr as f32 / 255., cg as f32 / 255., cb as f32 / 255., a) else { return };
    let mut p = Paint::default();
    p.set_color(color);
    p.anti_alias = true;
    let blur = sh.blur as f32 * s;
    let base = r.translate(vec2(sh.offset[0] as f32, sh.offset[1] as f32) * s);
    for i in 0..LAYERS {
        let grow = blur * ((i as f32 + 0.5) / LAYERS as f32 - 0.5);
        if let Some(path) = rounded(base.expand(grow), [(rad + grow).max(0.); 4]) {
            pix.fill_path(&path, &p, tiny_skia::FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// A card as the board draws it: shadow, paper, hairline edge, title bar, then its content.
fn card(pix: &mut Pixmap, text: &Text, o: &Item, r: Rect, s: f32, images: &Path, screens: &HashMap<u64, String>) {
    let term = o.kind < SKETCH;
    let rad = (14. * s).floor();
    shadow(pix, r, rad, s);
    let sheet = match o.kind {
        NOTE => P.note,
        SKETCH => P.sheet,
        _ => P.surface,
    };
    fill(pix, r, [rad; 4], sheet);
    let head = Rect::from_min_size(r.min, vec2(r.width(), 38. * s));
    let body = Rect::from_min_max(head.left_bottom(), r.max);
    if term {
        let r11 = 11. * s;
        fill(pix, body.shrink(s), [0., 0., r11, r11], P.terminal);
        let tint = workspace::TINT[o.tint.min(4)];
        polyline(pix, &[head.left_bottom() + vec2(4. * s, -s), head.right_bottom() - vec2(4. * s, s)], 2. * s, tint);
    }
    outline(pix, r, rad, s, P.line);
    let clip = r.shrink(2. * s);
    // Title bar: the kind's icon and the name (terminals show their provider's name).
    if let Some(c) = glyph(model::glyph(o.kind)) {
        let g = text.layout(&c.to_string(), FontFamily::Name("lucide".into()), 17. * s, f32::INFINITY, 1);
        text.paint(pix, &g, head.left_center() + vec2(21. * s, 0.) - text.size(&g) * 0.5, P.ink, clip);
    }
    let name = if term { library::heading(o) } else { short(o.name(), 12) };
    text.draw(pix, &name, FontFamily::Name("bold".into()), 15. * s, P.ink, head.left_center() + vec2(39. * s, 0.), head.width() - 52. * s, 1, clip, true);
    match o.kind {
        SKETCH => {
            polyline(pix, &[head.left_bottom(), head.right_bottom()], s, P.line_soft);
            sketch(pix, o, body, s);
        }
        NOTE => {
            // The note's text field: 12 units in, plus the text edit's own 4 by 2 margin.
            let field = body.shrink(12. * s);
            text.draw(pix, &o.body, FontFamily::Proportional, 15. * s, P.ink, field.min + vec2(4., 2.) * s, field.width() - 8. * s, usize::MAX, field.expand(s), false);
        }
        IMAGE => {
            let area = body.shrink(5. * s);
            if !image_into(pix, &images.join(format!("{}.png", o.id)), area) {
                text.draw(pix, "Image unavailable", FontFamily::Proportional, 12. * s, P.muted, pos2(area.left() + 12. * s, area.center().y), area.width(), 1, area, true);
            }
        }
        _ if term => {
            let area = body.shrink(11. * s);
            match screens.get(&o.id).map(|t| t.trim_end()).filter(|t| !t.trim().is_empty()) {
                Some(t) => {
                    text.draw(pix, t, FontFamily::Monospace, 12.5 * s, SCREEN_TEXT, area.min, area.width(), 400, area, false);
                }
                None => {
                    let at = pos2(area.left(), area.top() + 8. * s);
                    text.draw(pix, "Session not running", FontFamily::Proportional, 13. * s, SCREEN_MUTED, at, area.width(), 1, area, false);
                }
            }
        }
        _ => {}
    }
}

/// A sketch's ink, clipped to its drawing area as the board clips it.
fn sketch(pix: &mut Pixmap, o: &Item, body: Rect, s: f32) {
    let (x0, y0) = (body.min.x.floor(), body.min.y.floor());
    let (w, h) = ((body.max.x.ceil() - x0).max(1.) as u32, (body.max.y.ceil() - y0).max(1.) as u32);
    let Some(mut sheet) = Pixmap::new(w, h) else { return };
    ink::raster_at(&mut sheet, o, s, body.min - pos2(x0, y0));
    pix.draw_pixmap(x0 as i32, y0 as i32, sheet.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

/// Draws an image file fitted (contain) into `area`. False when it can't be read.
fn image_into(pix: &mut Pixmap, path: &Path, area: Rect) -> bool {
    let Ok(img) = image::open(path) else { return false };
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    if iw < 1. || ih < 1. || area.width() < 1. || area.height() < 1. {
        return false;
    }
    let k = (area.width() / iw).min(area.height() / ih);
    let (tw, th) = ((iw * k).round().max(1.) as u32, (ih * k).round().max(1.) as u32);
    let rgba = image::imageops::resize(&img.into_rgba8(), tw, th, image::imageops::FilterType::Triangle);
    let mut data = rgba.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        for c in &mut px[..3] {
            *c = ((*c as u16 * a + 127) / 255) as u8;
        }
    }
    let Some(size) = tiny_skia::IntSize::from_wh(tw, th) else { return false };
    let Some(src) = Pixmap::from_vec(data, size) else { return false };
    let x = (area.center().x - tw as f32 / 2.).round() as i32;
    let y = (area.center().y - th as f32 / 2.).round() as i32;
    pix.draw_pixmap(x, y, src.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    true
}

/// Where `data/images` keeps image assets (library.rs reads the same folder).
fn images_dir() -> PathBuf {
    Path::new(crate::terminal::root()).join("data/images")
}

/// The save dialog for an export. Tests never open a native dialog: their files go to a
/// scratch folder per test thread instead.
#[cfg(not(test))]
fn save_path(title: &str, name: &str, filter: (&str, &str)) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(name)
        .add_filter(filter.0, &[filter.1])
        .save_file()
}
#[cfg(test)]
fn save_path(_: &str, name: &str, _: (&str, &str)) -> Option<PathBuf> {
    Some(test_saves().join(name))
}
#[cfg(test)]
pub(crate) fn test_saves() -> PathBuf {
    let thread = format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_alphanumeric(), "");
    let dir = Path::new(crate::terminal::root())
        .join("build/qa-local/export-saves")
        .join(format!("{}-{thread}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

/// The suggested file name of a selection export.
pub(crate) fn selection_file(project: &str) -> String {
    format!("{} selection.png", file_stem(project))
}

impl App {
    /// Selected items that are on the open board, or None when nothing is selected.
    fn picked(&self) -> Option<Vec<u64>> {
        let ids: Vec<u64> = self.data.items.iter().filter(|o| self.ed.is(o.id)).map(|o| o.id).collect();
        (!ids.is_empty()).then_some(ids)
    }
    /// The open board, or only `only`, as a picture within `pixels`.
    fn picture(&self, ctx: &Context, only: Option<&[u64]>, pixels: f32) -> Result<Pixmap, String> {
        let screens = self.screens(&self.data.items);
        render_with(ctx, &self.data.items, &self.data.links, &images_dir(), &screens, only, pixels)
    }
    /// Export selection as PNG… (Ctrl+Shift+E, palette, project menu): the selected items and
    /// the links between them, with the same margins as a board export.
    pub(crate) fn export_selection(&mut self, ctx: &Context) {
        let Some(only) = self.picked() else {
            self.notice = "Select items to export first · Export PNG saves the whole board".into();
            return;
        };
        let name = selection_file(&self.data.library.project);
        let Some(path) = save_path("Export selection as PNG", &name, ("PNG image", "png")) else { return };
        self.notice = match self
            .picture(ctx, Some(&only), MAX_PIXELS)
            .and_then(|pix| pix.encode_png().map_err(|e| e.to_string()))
            .and_then(|bytes| fs::write(&path, bytes).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("Exported {}", path.file_name().unwrap_or_default().to_string_lossy()),
            Err(e) => format!("Export failed: {e}"),
        };
    }
    /// Copy as image (Ctrl+Shift+C, palette): the selection, or the whole board when nothing is
    /// selected, onto the clipboard as PNG and bitmap, ready to paste into chats and documents.
    pub(crate) fn copy_image(&mut self, ctx: &Context) {
        let only = self.picked();
        let copied = self.picture(ctx, only.as_deref(), CLIP_PIXELS).and_then(|pix| clipboard::put_image(&pix));
        self.notice = match (copied, only.map(|ids| ids.len())) {
            (Ok(()), None) => "Copied the board as an image".into(),
            (Ok(()), Some(1)) => "Copied 1 item as an image".into(),
            (Ok(()), Some(n)) => format!("Copied {n} items as an image"),
            (Err(e), _) => format!("Copy failed: {e}"),
        };
    }
    /// Ctrl+Shift+E and Ctrl+Shift+C, only while the board has the keyboard: a focused terminal
    /// keeps Ctrl+Shift+C to copy its own selection, and text fields keep their copy.
    pub(crate) fn export_keys(&mut self, ctx: &Context) {
        if !self.board_keys(ctx) || self.ux.overlay_open() {
            return;
        }
        let chord = Modifiers::CTRL | Modifiers::SHIFT;
        let (export, copy) = ctx.input_mut(|i| {
            let export = i.consume_key(chord, Key::E);
            // egui-winit reports Ctrl+Shift+C as a Copy event, like Ctrl+C: Shift tells them
            // apart. Take the event so the board does not also copy the items as text.
            let shifted = i.modifiers.shift && i.events.iter().any(|e| matches!(e, Event::Copy));
            if shifted {
                i.events.retain(|e| !matches!(e, Event::Copy));
            }
            (export, i.consume_key(chord, Key::C) || shifted)
        });
        if export {
            self.export_selection(ctx);
        }
        if copy {
            self.copy_image(ctx);
        }
    }

    /// Sample boards for the export captures: `export-ink` (the ink board), `export-connect`
    /// (the connect board) and `export-selection` (the connect board's flow selected).
    pub(crate) fn export_scene(&mut self, ctx: &Context) {
        if self.shot.starts_with("export-ink") {
            self.ink_scene();
        } else if self.shot.starts_with("export-frames") {
            self.frames_scene();
        } else {
            self.connect_scene(ctx);
        }
        self.ed.guides.clear();
        for o in &mut self.data.items {
            o.locked = false;
        }
        self.ed.selected = if self.shot.starts_with("export-selection") {
            // The checkout flow: its four steps and the arrows between them.
            vec![4, 5, 6, 7, 9, 10, 11]
        } else {
            vec![]
        };
    }
    /// Writes build/<mode>-board.png once the capture's fonts and layout have settled, next to
    /// the window capture build/<mode>.png of the same board.
    pub(crate) fn export_capture(&mut self, ctx: &Context) {
        let mode = self.shot_mode().to_string();
        if !mode.starts_with("export-") || self.frames != 90 {
            return;
        }
        let build = Path::new(crate::terminal::root()).join("build");
        // The connect board's reference image is the `paper` capture, as on the board.
        let images = build.join("export-images");
        let _ = fs::create_dir_all(&images);
        let _ = fs::copy(build.join("paper.png"), images.join("2.png"));
        let only = (mode == "export-selection").then(|| self.ed.selected.clone());
        let screens = self.screens(&self.data.items);
        let out = build.join(format!("{}-board.png", self.ux.shot_name(&self.shot)));
        let written = render_with(ctx, &self.data.items, &self.data.links, &images, &screens, only.as_deref(), MAX_PIXELS)
            .and_then(|pix| pix.encode_png().map_err(|e| e.to_string()))
            .and_then(|bytes| fs::write(&out, bytes).map_err(|e| e.to_string()));
        if let Err(e) = written {
            self.notice = format!("Export failed: {e}");
        } else if only.is_some() {
            self.notice = format!("Exported {}", out.file_name().unwrap_or_default().to_string_lossy());
        }
    }
}

/// A portable board.
#[derive(Serialize, Deserialize)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub exported: u64,
    pub items: Vec<Item>,
    #[serde(default)]
    pub links: Vec<(u64, u64)>,
    /// Item id to base64 PNG.
    #[serde(default)]
    pub images: BTreeMap<u64, String>,
}

/// Packs a board into bundle bytes. Returns the bytes and how many images were missing.
pub fn pack(name: &str, items: &[Item], links: &[(u64, u64)], images: &Path) -> Result<(Vec<u8>, usize), String> {
    let mut out = Bundle {
        format: FORMAT.into(),
        version: BUNDLE_VERSION,
        name: name.to_string(),
        exported: storage::now(),
        items: items.to_vec(),
        links: links.to_vec(),
        images: BTreeMap::new(),
    };
    let mut missing = 0;
    for o in &mut out.items {
        o.folder.clear();
        if o.kind == IMAGE {
            match fs::read(images.join(format!("{}.png", o.id))) {
                Ok(bytes) => {
                    out.images.insert(o.id, base64::engine::general_purpose::STANDARD.encode(bytes));
                }
                Err(_) => missing += 1,
            }
        }
    }
    let bytes = serde_json::to_vec(&out).map_err(|e| e.to_string())?;
    Ok((bytes, missing))
}

/// A board read from a bundle, with fresh ids.
pub struct Unpacked {
    pub name: String,
    pub items: Vec<Item>,
    pub links: Vec<(u64, u64)>,
}

/// Reads bundle bytes, writes its images into `images` under new ids taken from `next`,
/// and points every item at `folder`. On failure no image files are left behind.
pub fn unpack(bytes: &[u8], images: &Path, next: &mut u64, folder: &str) -> Result<Unpacked, String> {
    let b: Bundle = serde_json::from_slice(bytes).map_err(|_| "This file isn't a Folio bundle".to_string())?;
    if b.format != FORMAT {
        return Err("This file isn't a Folio bundle".into());
    }
    if b.version > BUNDLE_VERSION {
        return Err("This bundle needs a newer version of Folio".into());
    }
    if b.items.len() > 50_000 {
        return Err("This bundle has too many items".into());
    }
    let mut written = vec![];
    let result = (|| {
        fs::create_dir_all(images).map_err(|e| e.to_string())?;
        let mut map = HashMap::new();
        let mut items = vec![];
        let mut id = *next;
        for mut o in b.items {
            if map.contains_key(&o.id) {
                continue;
            }
            while images.join(format!("{id}.png")).exists() {
                id += 1;
            }
            if o.kind == IMAGE {
                if let Some(data) = b.images.get(&o.id) {
                    let raw = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|_| "An embedded image is damaged".to_string())?;
                    let img = decode(&raw)?;
                    let path = images.join(format!("{id}.png"));
                    if raw.starts_with(b"\x89PNG") {
                        fs::write(&path, &raw).map_err(|e| e.to_string())?;
                    } else {
                        img.save(&path).map_err(|e| e.to_string())?;
                    }
                    written.push(path);
                }
            }
            map.insert(o.id, id);
            o.id = id;
            o.folder = folder.to_string();
            items.push(o);
            id += 1;
        }
        let links = b
            .links
            .iter()
            .filter_map(|(a, c)| Some((*map.get(a)?, *map.get(c)?)))
            .filter(|(a, c)| a != c)
            .collect();
        *next = id;
        Ok(Unpacked { name: b.name.clone(), items, links })
    })();
    if result.is_err() {
        for f in written {
            let _ = fs::remove_file(f);
        }
    }
    result
}

/// Decodes an embedded image with size limits.
fn decode(raw: &[u8]) -> Result<image::DynamicImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(raw))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| "An embedded image can't be read".to_string())
}


#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(crate::terminal::root())
            .join("build/qa-local/export")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn board(dir: &Path) -> (Vec<Item>, Vec<(u64, u64)>) {
        let mut note = Item::new(1, NOTE, -300., -100., "C:/private/path".into());
        note.body = "Keep the navbar".into();
        let mut sketch = Item::new(2, SKETCH, 0., -150., "C:/private/path".into());
        sketch.lines = vec![vec![[10., 10.], [200., 120.]]];
        let mut image = Item::new(3, IMAGE, 520., -150., "C:/private/path".into());
        image.w = 200.;
        image.h = 160.;
        image.body = "shot.png".into();
        let pic = image::RgbaImage::from_fn(40, 30, |x, _| image::Rgba([x as u8 * 6, 90, 160, 255]));
        pic.save(dir.join("3.png")).unwrap();
        let term = Item::new(4, 3, 0., 260., "C:/private/path".into());
        (vec![note, sketch, image, term], vec![(1, 2), (2, 4), (3, 4)])
    }
    /// A context with fonts laid out like the app's (bold and icons fall back to the default).
    fn fonts() -> Context {
        let ctx = Context::default();
        let mut f = FontDefinitions::default();
        for name in ["bold", "lucide"] {
            f.families.insert(FontFamily::Name(name.into()), f.families[&FontFamily::Proportional].clone());
        }
        ctx.set_fonts(f);
        let _ = ctx.run(RawInput::default(), |_| {});
        ctx
    }
    fn rgb(pix: &Pixmap, x: f32, y: f32) -> [u8; 3] {
        let p = pix.pixel(x as u32, y as u32).unwrap();
        [p.red(), p.green(), p.blue()]
    }
    fn close(a: [u8; 3], b: Color32, tol: i32) -> bool {
        let b = [b.r(), b.g(), b.b()];
        a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
    }
    fn pen(color: u8, size: u8) -> Pen {
        Pen { color, size, marker: false }
    }

    #[test]
    fn bundle_roundtrip() {
        let src = scratch("src");
        let dst = scratch("dst");
        let (items, links) = board(&src);
        let (bytes, missing) = pack("Nav study", &items, &links, &src).unwrap();
        assert_eq!(missing, 0);
        assert!(!String::from_utf8_lossy(&bytes).contains("private"), "local paths stay private");
        // Existing files force fresh ids around them.
        fs::write(dst.join("100.png"), b"keep").unwrap();
        let mut next = 100;
        let got = unpack(&bytes, &dst, &mut next, "U:/new/board").unwrap();
        assert_eq!(got.name, "Nav study");
        assert_eq!(got.items.len(), 4);
        assert!(got.items.iter().all(|o| o.id > 100 && o.folder == "U:/new/board"));
        assert_eq!(next, got.items.iter().map(|o| o.id).max().unwrap() + 1);
        assert_eq!(fs::read(dst.join("100.png")).unwrap(), b"keep");
        let by_kind = |k: usize| got.items.iter().find(|o| o.kind == k).unwrap();
        assert_eq!(by_kind(NOTE).body, "Keep the navbar");
        assert_eq!(by_kind(SKETCH).lines, items[1].lines);
        let img = image::open(dst.join(format!("{}.png", by_kind(IMAGE).id))).unwrap().into_rgba8();
        assert_eq!(img.dimensions(), (40, 30));
        assert_eq!(img.get_pixel(5, 5).0, [30, 90, 160, 255]);
        let ids = |k: usize| by_kind(k).id;
        assert_eq!(got.links, vec![(ids(NOTE), ids(SKETCH)), (ids(SKETCH), ids(3)), (ids(IMAGE), ids(3))]);
        // Not a bundle, or from the future.
        assert!(unpack(b"{}", &dst, &mut next, "").is_err());
        let future = String::from_utf8(bytes).unwrap().replace("\"version\":1", "\"version\":9");
        assert!(unpack(future.as_bytes(), &dst, &mut next, "").is_err());
        // A damaged image leaves nothing behind.
        let mut b: Bundle = serde_json::from_str(&future.replace("\"version\":9", "\"version\":1")).unwrap();
        b.images.insert(1, "!!!".into());
        b.items[0].kind = IMAGE;
        let before = fs::read_dir(&dst).unwrap().count();
        assert!(unpack(&serde_json::to_vec(&b).unwrap(), &dst, &mut next, "").is_err());
        assert_eq!(fs::read_dir(&dst).unwrap().count(), before);
    }

    #[test]
    fn png_render() {
        let dir = scratch("png");
        let (items, links) = board(&dir);
        let ctx = fonts();
        let screens = HashMap::from([(4, "PS> Write-Output 42\n42".to_string())]);
        let pix = render(&ctx, &items, &links, &dir, &screens).unwrap();
        // Bounds: x -300..720, y -150..672 plus margins, at 2 px per unit.
        assert_eq!(pix.width(), ((1020. + 112.) * 2.) as u32);
        let at = |x: f32, y: f32| rgb(&pix, (x + 356.) * 2., (y + 206.) * 2.);
        assert_eq!(at(-200., 60.), [255, 226, 139], "note fill");
        assert_eq!(at(300., 600.), [32, 34, 32], "terminal screen");
        assert_eq!(at(-340., 300.), [249, 240, 211], "paper");
        // Sketch ink along its stroke and image pixels inside the card.
        assert_eq!(at(105., -112. + 65.), [51, 51, 39]);
        let img = at(620., -150. + 38. + 61.);
        assert!(img[2] > 140 && img[1] < 110, "{img:?}");
        // Some text was drawn in the note body (dark pixels on yellow).
        let dark = (0..200)
            .flat_map(|x| (0..30).map(move |y| (x, y)))
            .filter(|&(x, y)| at(-288. + x as f32 * 0.5, -50. + y as f32 * 0.5)[0] < 150)
            .count();
        assert!(dark > 20, "note text pixels: {dark}");
        assert!(render(&ctx, &[], &[], &dir, &screens).is_err());
        assert_eq!(file_stem("a/b:c?"), "a-b-c-");
        assert_eq!(file_stem("  ..  "), "Folio board");
    }

    /// One item of every kind the board draws without a card (rectangle, ellipse, arrow, text,
    /// ink) plus a labeled link, checked pixel by pixel against the board's own geometry.
    fn shapes_board() -> (Vec<Item>, Vec<(u64, u64)>) {
        let mut note = Item::new(1, NOTE, 0., 0., String::new());
        note.body = String::new();
        let mut rect = Item::new(2, RECT, 300., 0., String::new());
        rect.pen = pen(4, 1);
        rect.fill = 1;
        rect.body = "Cart".into();
        let mut ell = Item::new(3, ELLIPSE, 600., 0., String::new());
        ell.pen = pen(3, 1);
        ell.fill = 2;
        ell.body = "Paid".into();
        let mut arrow = Item::new(4, ARROW, 0., 0., String::new());
        arrow.pen = pen(0, 1);
        arrow.set_ends(pos2(300., 620.), pos2(700., 620.));
        arrow.body = "go".into();
        let mut text = Item::new(5, TEXT, 0., 320., String::new());
        text.body = "Hello".into();
        text.pen = pen(1, 2);
        let mut ink = Item::new(6, DRAWING, 0., 0., String::new());
        ink.push_stroke(vec![[0., 400.], [200., 400.]], pen(1, 2));
        ink.push_stroke(vec![[0., 440.], [200., 440.]], Pen { color: 2, size: 1, marker: true });
        ink.wrap();
        let mut sketch = Item::new(7, SKETCH, 800., 300., String::new());
        (sketch.w, sketch.h) = (300., 220.);
        sketch.push_stroke(vec![[10., 10.], [200., 10.]], Pen::default());
        // A solid rectangle stacked above the note: the later item wins, as on the board.
        let mut top = Item::new(9, RECT, 100., 100., String::new());
        (top.w, top.h) = (80., 60.);
        top.pen = pen(4, 1);
        top.fill = 2;
        let mut items = vec![note, rect, ell, arrow, text, ink, sketch, top];
        links::set_label(&mut items, (1, 7), "uses");
        (items, vec![(1, 7)])
    }

    #[test]
    fn every_kind_matches_the_board() {
        let ctx = fonts();
        let (items, links) = shapes_board();
        let dir = scratch("kinds");
        let pix = render(&ctx, &items, &links, &dir, &HashMap::new()).unwrap();
        let min = items.iter().fold(pos2(f32::MAX, f32::MAX), |m, o| m.min(o.rect().min)) - vec2(MARGIN, MARGIN);
        let px = |p: Pos2| ((p - min) * SCALE).to_pos2();
        let at = |x: f32, y: f32| {
            let p = px(pos2(x, y));
            rgb(&pix, p.x, p.y)
        };
        let paper_fill = |o: &Item| theme::with(LIGHT, || shapes::fill_color(o).unwrap());
        let ink_of = |p: Pen| ink::ink_on(p, false);

        // Rectangle: outline on its edge, tinted fill inside, its label in the middle.
        assert!(close(at(300., 65.), ink_of(items[1].pen), 2), "rect outline {:?}", at(300., 65.));
        assert!(close(at(320., 20.), paper_fill(&items[1]), 1), "rect fill {:?}", at(320., 20.));
        let label = (0..40).flat_map(|x| (0..20).map(move |y| (x, y))).filter(|&(x, y)| at(380. + x as f32, 55. + y as f32)[2] < 200).count();
        assert!(label > 20, "rect label pixels: {label}");
        // Ellipse: solid fill, outline at its leftmost point, paper-colored label.
        assert!(close(at(690., 20.), paper_fill(&items[2]), 1), "ellipse fill {:?}", at(690., 20.));
        assert!(close(at(600., 65.), ink_of(items[2].pen), 2), "ellipse outline {:?}", at(600., 65.));
        let light = (0..60).flat_map(|x| (0..20).map(move |y| (x, y))).filter(|&(x, y)| at(660. + x as f32, 55. + y as f32)[0] > 200).count();
        assert!(light > 20, "ellipse label pixels: {light}");
        // Arrow: shaft, the tip and a wing of the head (shapes::heads at 100%), and the label
        // chip covering the shaft at the middle.
        let graphite = ink_of(Pen::default());
        assert!(close(at(400., 620.), graphite, 1), "arrow shaft");
        assert!(close(at(699.5, 620.), graphite, 2), "arrow tip");
        let [wing, tip, _] = shapes::heads(&items[3].path(), shapes::outline_width(items[3].pen), 0)[0];
        let mid = wing + (tip - wing) * 0.5;
        assert!(close(at(mid.x, mid.y), graphite, 6), "arrow head {:?}", at(mid.x, mid.y));
        let gw = ctx.fonts(|f| f.layout_no_wrap("go".into(), FontId::proportional(18. * SCALE), Color32::WHITE)).size().x / SCALE;
        assert!(close(at(500. - gw / 2. - 3., 620.), P.surface, 1), "label chip over the shaft {:?}", at(500. - gw / 2. - 3., 620.));
        // Text label in its ink.
        let red = ink_of(items[4].pen);
        let lit = (0..120).flat_map(|x| (0..50).map(move |y| (x, y))).filter(|&(x, y)| close(at(6. + x as f32, 324. + y as f32), red, 3)).count();
        assert!(lit > 100, "text pixels: {lit}");
        // Ink: the pen stroke's centre at full ink, the highlighter a translucent wash.
        assert!(close(at(100., 400.), red, 1), "ink {:?}", at(100., 400.));
        let wash = at(100., 440.);
        assert!(wash[0] > 245 && (212..232).contains(&wash[1]) && (125..160).contains(&wash[2]), "highlighter {wash:?}");
        // Sketch: sheet paper and its ink, below the header.
        assert!(close(at(1050., 470.), P.sheet, 1));
        assert!(close(at(905., 348.), graphite, 1), "sketch ink {:?}", at(905., 348.));
        // Stacking: the solid rectangle covers the note; the note shows elsewhere.
        assert!(close(at(140., 130.), paper_fill(&items[7]), 1), "top rect {:?}", at(140., 130.));
        assert!(close(at(30., 150.), P.note, 1));
        // Link: on the board's curve, its chevron, and the label pill above it.
        let (ra, rb) = (items[0].rect(), items[6].rect());
        let q = links::curve(ra, rb, 0.25);
        assert!(close(at(q.x, q.y), P.accent, 1), "link curve {:?}", at(q.x, q.y));
        let c = links::link_ctrl(ra, rb);
        let [w0, _] = links::wings(&c, 10., 6.).unwrap();
        let m = w0 + (c[3] - w0) * 0.5;
        assert!(close(at(m.x, m.y), P.accent, 8), "link head {:?}", at(m.x, m.y));
        let g = ctx.fonts(|f| f.layout_no_wrap("uses".into(), FontId::proportional(13.), Color32::WHITE));
        let pill = links::pill(links::bezier(&c, 0.5), g.size(), 13.);
        assert!(close(at(pill.center().x, pill.top() + 1.8), P.surface, 2), "label pill {:?}", at(pill.center().x, pill.top() + 1.8));
        let edge = at(pill.left() + 0.2, pill.center().y);
        assert!(edge[1] < 235, "pill edge {edge:?}");

        // Only a selection: its own bounds, and links to items left out are left out too.
        let sel = render_with(&ctx, &items, &links, &dir, &HashMap::new(), Some(&[2, 3, 4]), MAX_PIXELS).unwrap();
        assert_eq!((sel.width(), sel.height()), (((780. - 286.) + 112.) as u32 * 2, (634. + 112.) as u32 * 2));
        let at = |x: f32, y: f32| rgb(&sel, (x - 286. + MARGIN) * SCALE, (y + MARGIN) * SCALE);
        assert!(close(at(300., 65.), ink_of(items[1].pen), 2), "selected rect");
        assert!(!close(at(q.x, q.y), P.accent, 30), "the link is not in the selection");
        assert!(render_with(&ctx, &items, &links, &dir, &HashMap::new(), Some(&[404]), MAX_PIXELS).is_err());
        // The clipboard budget scales big boards down instead of failing.
        let small = render_with(&ctx, &items, &links, &dir, &HashMap::new(), None, 1e6).unwrap();
        assert!(small.width() * small.height() <= 1_010_000 && small.width() > 200, "{}x{}", small.width(), small.height());
    }

    /// Ctrl+Shift+C copies the board (or the selection) as an image, Ctrl+Shift+E exports the
    /// selection, plain Ctrl+C still copies items, and a focused terminal keeps Ctrl+Shift+C.
    #[test]
    fn copy_and_export_selection_keys() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.library.hidden = true;
        app.data.library.project = "Keys board".into();
        let r = rr(0., 0., 1220., 770.);
        let chord = Modifiers { ctrl: true, shift: true, command: true, ..Default::default() };
        let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
        // One frame like `test_frame`, with modifiers held. Returns whether the board's copy
        // event was left for others and what egui copied as text.
        let frame = |a: &mut App, modifiers: Modifiers, events: Vec<Event>| {
            let mut raw = RawInput { screen_rect: Some(r), modifiers, events, ..Default::default() };
            a.input_hook(&mut raw);
            let mut left = false;
            let out = ctx.run(raw, |ctx| {
                a.ux_begin(ctx, r);
                left = ctx.input(|i| i.events.contains(&Event::Copy));
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| a.board(ui, r, ctx));
                a.ux_end(ctx, r);
            });
            let text = out.platform_output.commands.iter().any(|c| matches!(c, OutputCommand::CopyText(_)));
            (left, text)
        };
        let toast = |a: &App| a.ux.toasts.list.last().map(|t| t.text.clone()).unwrap_or_default();
        let size = |png: &[u8]| {
            let img = image::load_from_memory(png).unwrap();
            (img.width(), img.height())
        };
        frame(&mut app, Modifiers::NONE, vec![]);
        app.ed.selected.clear();
        clipboard::take_test_copy();
        let (left, _) = frame(&mut app, chord, vec![Event::Copy]);
        assert!(!left, "the image copy takes the event");
        let (png, dib) = clipboard::take_test_copy().expect("the board went to the clipboard");
        let board = size(&png);
        assert_eq!(&dib[4..12], &[board.0.to_le_bytes(), board.1.to_le_bytes()].concat()[..], "bitmap matches the PNG");
        assert_eq!(toast(&app), "Copied the board as an image");
        // With a selection, only the selection.
        let note = app.data.items.iter().find(|o| o.kind == NOTE).unwrap().id;
        app.ed.selected = vec![note];
        frame(&mut app, chord, vec![Event::Copy]);
        let (png, _) = clipboard::take_test_copy().unwrap();
        assert!(size(&png).0 < board.0, "{:?} vs {board:?}", size(&png));
        assert_eq!(toast(&app), "Copied 1 item as an image");
        // Plain Ctrl+C copies the items, not a picture.
        let (_, text) = frame(&mut app, ctrl, vec![Event::Copy]);
        assert!(text && clipboard::take_test_copy().is_none());
        // Ctrl+Shift+E saves the selection.
        let file = test_saves().join("Keys board selection.png");
        let _ = fs::remove_file(&file);
        let e = Event::Key { key: Key::E, physical_key: None, pressed: true, repeat: false, modifiers: chord };
        frame(&mut app, chord, vec![e]);
        assert_eq!(size(&fs::read(&file).unwrap()), size(&png));
        assert!(toast(&app).starts_with("Exported"), "{}", toast(&app));
        // A focused terminal keeps Ctrl+Shift+C for its own selection.
        app.add(3, &ctx).unwrap();
        assert!(app.focus.is_some());
        let (left, _) = frame(&mut app, chord, vec![Event::Copy]);
        assert!(left && clipboard::take_test_copy().is_none(), "the terminal keeps the copy");
    }
}
