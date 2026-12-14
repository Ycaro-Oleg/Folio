//! Board export: PNG renders with tiny-skia and portable `.folio` bundles.
//!
//! Text in the PNG uses the same fonts as the app: glyphs are laid out with egui and copied
//! from its font atlas, so notes and headers look the way they do on the canvas.
//! A bundle is one JSON file with the board and every image embedded as base64 PNG.
//! Local paths never leave the machine: item folders are cleared on export and set to the
//! new project's folder on import.
use super::*;
use base64::Engine;
use eframe::egui::text::{LayoutJob, LayoutSection, TextFormat, TextWrapping};
use std::collections::BTreeMap;
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};

pub const FORMAT: &str = "folio-bundle";
pub const BUNDLE_VERSION: u32 = 1;
/// Export pixels per board unit before size limits apply.
const SCALE: f32 = 2.;
const MAX_SIDE: f32 = 8000.;
const MAX_PIXELS: f32 = 40e6;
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
fn fill(pix: &mut Pixmap, r: Rect, rad: [f32; 4], c: Color32) {
    if let Some(path) = rounded(r, rad) {
        pix.fill_path(&path, &paint(c), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
}
fn outline(pix: &mut Pixmap, r: Rect, rad: f32, width: f32, c: Color32) {
    let r = r.shrink(width / 2.);
    if let Some(path) = rounded(r, [rad; 4]) {
        let pen = tiny_skia::Stroke { width, ..Default::default() };
        pix.stroke_path(&path, &paint(c), &pen, Transform::identity(), None);
    }
}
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
    if let Some(path) = PathBuilder::from_circle(c.x, c.y, r) {
        pix.fill_path(&path, &paint(col), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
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

/// Lays text out with egui and copies glyph coverage from the font atlas.
struct Text<'a> {
    ctx: &'a Context,
    ppp: f32,
}
impl Text<'_> {
    /// Draws `s` with its top-left at `at` (pixels). `size` and `wrap` are in pixels.
    /// With `center` the block is centered vertically on `at.y`. Returns the block height.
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
    ) -> f32 {
        if s.is_empty() || size < 2. || wrap < 4. {
            return 0.;
        }
        let job = LayoutJob {
            text: s.to_owned(),
            sections: vec![LayoutSection {
                leading_space: 0.,
                byte_range: 0..s.len(),
                format: TextFormat::simple(FontId::new(size / self.ppp, family), color),
            }],
            wrap: TextWrapping {
                max_width: wrap / self.ppp,
                max_rows: rows,
                break_anywhere: false,
                overflow_character: Some('…'),
            },
            ..Default::default()
        };
        let galley = self.ctx.fonts(|f| f.layout_job(job));
        let height = galley.size().y * self.ppp;
        let origin = if center { pos2(at.x, at.y - height / 2.) } else { at };
        let atlas = self.ctx.fonts(|f| f.texture_atlas());
        let atlas = atlas.lock();
        let img = atlas.image();
        let aw = img.size[0];
        let (w, h) = (pix.width() as i32, pix.height() as i32);
        let clip = clip.intersect(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32)));
        let data = pix.pixels_mut();
        for row in &galley.rows {
            for g in &row.glyphs {
                let uv = g.uv_rect;
                if uv.is_nothing() {
                    continue;
                }
                let lt = (g.pos.to_vec2() + uv.offset) * self.ppp;
                let x0 = (origin.x + lt.x).round() as i32;
                let y0 = (origin.y + lt.y).round() as i32;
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
        height
    }
}

/// Lucide codepoint for an icon name.
fn glyph(name: &str) -> Option<char> {
    static MAP: OnceLock<HashMap<String, u32>> = OnceLock::new();
    let map = MAP.get_or_init(|| serde_json::from_str(include_str!("../assets/codepoints.json")).unwrap_or_default());
    map.get(name).and_then(|&c| char::from_u32(c))
}

/// Same curve as the canvas link.
fn link(pix: &mut Pixmap, a: Rect, b: Rect, s: f32) {
    let delta = b.center() - a.center();
    let u = if delta.x.abs() > delta.y.abs() { vec2(delta.x.signum(), 0.) } else { vec2(0., delta.y.signum()) };
    let start = a.center() + u * a.size() * 0.5;
    let end = b.center() - u * b.size() * 0.5;
    let d = u * (end.distance(start) * 0.42);
    let pts: Vec<Pos2> = (0..=40)
        .map(|i| {
            let t = i as f32 / 40.;
            start + (end - start) * t * t * (3. - 2. * t) + d * 3. * t * (1. - t) * (1. - 2. * t)
        })
        .collect();
    polyline(pix, &pts, 2. * s, P.accent);
    circle(pix, start, 4. * s, P.accent);
    for n in [-1., 1.] {
        polyline(pix, &[end, end - u * 10. * s + u.rot90() * n * 6. * s], 2. * s, P.accent);
    }
}

/// Renders a board to a pixmap. `images` is the folder with `<id>.png` assets and
/// `screens` the visible text of live terminals.
pub fn render(
    ctx: &Context,
    items: &[Item],
    links: &[(u64, u64)],
    images: &Path,
    screens: &HashMap<u64, String>,
) -> Result<Pixmap, String> {
    if items.is_empty() {
        return Err("This board is empty".into());
    }
    let mut bounds = Rect::NOTHING;
    for o in items {
        bounds = bounds.union(rr(o.x, o.y, o.w, o.h));
    }
    let b = bounds.expand(56.);
    let s = SCALE
        .min(MAX_SIDE / b.width())
        .min(MAX_SIDE / b.height())
        .min((MAX_PIXELS / (b.width() * b.height())).sqrt())
        .max(0.05);
    let (w, h) = ((b.width() * s).ceil() as u32, (b.height() * s).ceil() as u32);
    let mut pix = Pixmap::new(w.max(1), h.max(1)).ok_or("Board too large to export")?;
    pix.fill(skia(P.paper));
    // Dot grid aligned with the canvas.
    let gap = 23.;
    let dot = DOT;
    let mut gx = (b.min.x / gap).ceil() * gap;
    while gx < b.max.x {
        let mut gy = (b.min.y / gap).ceil() * gap;
        while gy < b.max.y {
            circle(&mut pix, pos2((gx - b.min.x) * s, (gy - b.min.y) * s), 0.8 * s, dot);
            gy += gap;
        }
        gx += gap;
    }
    let at = |o: &Item| Rect::from_min_size(pos2((o.x - b.min.x) * s, (o.y - b.min.y) * s), vec2(o.w, o.h) * s);
    let rects: HashMap<u64, Rect> = items.iter().map(|o| (o.id, at(o))).collect();
    for (a, c) in links {
        if let (Some(ra), Some(rc)) = (rects.get(a), rects.get(c)) {
            link(&mut pix, *ra, *rc, s);
        }
    }
    let text = Text { ctx, ppp: ctx.pixels_per_point() };
    for o in items {
        card(&mut pix, &text, o, rects[&o.id], s, images, screens);
    }
    Ok(pix)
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

fn card(pix: &mut Pixmap, text: &Text, o: &Item, r: Rect, s: f32, images: &Path, screens: &HashMap<u64, String>) {
    let kind = library::Kind::of(o.kind);
    let rad = 14. * s;
    for i in 1..=6 {
        fill(pix, r.translate(vec2(0., 3. * s)).expand(i as f32 * 1.4 * s), [rad + i as f32; 4], Color32::from_black_alpha(3));
    }
    fill(pix, r, [rad; 4], if kind == library::Kind::Note { P.note } else { P.surface });
    let head = Rect::from_min_size(r.min, vec2(r.width(), 38. * s));
    let body = Rect::from_min_max(head.left_bottom(), r.max);
    let term = kind == library::Kind::Agent;
    if term {
        let r11 = 11. * s;
        fill(pix, body.shrink(s), [0., 0., r11, r11], terminal::DARK);
        let tint = workspace::TINT[o.tint.min(4)];
        polyline(pix, &[head.left_bottom() + vec2(4. * s, -s), head.right_bottom() - vec2(4. * s, s)], 2. * s, tint);
    } else if kind == library::Kind::Sketch {
        polyline(pix, &[head.left_bottom(), head.right_bottom()], s, P.line);
    }
    outline(pix, r, rad, s, P.line);
    let clip = r.shrink(2. * s);
    if let Some(c) = glyph(kind.glyph()) {
        text.draw(pix, &c.to_string(), FontFamily::Name("lucide".into()), 17. * s, P.ink, pos2(head.left() + 12. * s, head.center().y), 30. * s, 1, clip, true);
    }
    let name = library::heading(o);
    text.draw(pix, &name, FontFamily::Name("bold".into()), 15. * s, P.ink, pos2(head.left() + 39. * s, head.center().y), head.width() - 52. * s, 1, clip, true);
    match kind {
        library::Kind::Sketch => {
            for line in &o.lines {
                let pts: Vec<Pos2> = line.iter().map(|p| body.min + Vec2::from(*p) * s).collect();
                polyline(pix, &pts, 2.25 * s, P.ink);
            }
        }
        library::Kind::Note | library::Kind::Other => {
            let area = body.shrink(12. * s);
            text.draw(pix, &o.body, FontFamily::Proportional, 15. * s, P.ink, area.min, area.width(), 400, area, false);
        }
        library::Kind::Image => {
            let area = body.shrink(5. * s);
            if !image_into(pix, &images.join(format!("{}.png", o.id)), area) {
                text.draw(pix, "Image unavailable", FontFamily::Proportional, 12. * s, P.muted, pos2(area.left() + 12. * s, area.center().y), area.width(), 1, area, true);
            }
        }
        library::Kind::Agent => {
            let area = body.shrink(11. * s);
            match screens.get(&o.id).map(|t| t.trim_end()).filter(|t| !t.trim().is_empty()) {
                Some(t) => {
                    text.draw(pix, t, FontFamily::Monospace, 12.5 * s, SCREEN_TEXT, area.min, area.width(), 400, area, false);
                }
                None => {
                    let muted = SCREEN_MUTED;
                    text.draw(pix, "Session not running", FontFamily::Proportional, 13. * s, muted, pos2(area.left(), area.top() + 8. * s), area.width(), 1, area, false);
                }
            }
        }
    }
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
        let ctx = Context::default();
        let mut f = FontDefinitions::default();
        for name in ["bold", "lucide"] {
            f.families.insert(FontFamily::Name(name.into()), f.families[&FontFamily::Proportional].clone());
        }
        ctx.set_fonts(f);
        let _ = ctx.run(RawInput::default(), |_| {});
        let screens = HashMap::from([(4, "PS> Write-Output 42\n42".to_string())]);
        let pix = render(&ctx, &items, &links, &dir, &screens).unwrap();
        // Bounds: x -300..720, y -150..672 plus margins, at 2 px per unit.
        assert_eq!(pix.width(), ((1020. + 112.) * 2.) as u32);
        let at = |x: f32, y: f32| {
            let p = pix.pixel(((x + 356.) * 2.) as u32, ((y + 206.) * 2.) as u32).unwrap();
            [p.red(), p.green(), p.blue()]
        };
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
}
