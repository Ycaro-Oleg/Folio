#![windows_subsystem = "windows"]
mod context;
mod library;
mod terminal;
mod workspace;
use context::{fit_image, IMAGE};
use eframe::egui::*;
use library::{short, Browser, Library};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use terminal::{Terminal, NAMES, ROOT};
const PAPER: Color32 = Color32::from_rgb(249, 240, 211);
const CARD: Color32 = Color32::from_rgb(255, 251, 236);
const INK: Color32 = Color32::from_rgb(51, 51, 39);
const SOFT: Color32 = Color32::from_rgb(108, 102, 81);
const LINE: Color32 = Color32::from_rgb(211, 199, 162);
const GREEN: Color32 = Color32::from_rgb(29, 94, 73);
const HOVER: Color32 = Color32::from_rgb(238, 230, 202);
fn rr(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn text(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32, bold: bool) {
    p.text(
        at,
        Align2::LEFT_CENTER,
        s,
        FontId::new(
            size,
            if bold {
                FontFamily::Name("bold".into())
            } else {
                FontFamily::Proportional
            },
        ),
        col,
    );
}
fn icon(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32) {
    static CODES: OnceLock<HashMap<String, u32>> = OnceLock::new();
    let map = CODES
        .get_or_init(|| serde_json::from_str(include_str!("../assets/codepoints.json")).unwrap());
    let ch = char::from_u32(*map.get(s).unwrap_or(&57400)).unwrap();
    p.text(
        at,
        Align2::CENTER_CENTER,
        ch,
        FontId::new(size, FontFamily::Name("lucide".into())),
        col,
    );
}
fn surface(p: &Painter, r: Rect, rad: u8, c: Color32, edge: Color32) {
    for i in 1..=6 {
        p.rect_filled(
            r.translate(vec2(0., 3.)).expand(i as f32 * 1.4),
            rad,
            Color32::from_black_alpha(3),
        );
    }
    p.rect(r, rad, c, Stroke::new(1_f32, edge), StrokeKind::Inside);
}
fn btn(ui: &mut Ui, r: Rect, ic: &str, title: &str, tip: &str, active: bool) -> bool {
    let res = ui
        .interact(
            r,
            ui.id().with((ic, tip, r.min.x as i32, r.min.y as i32)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui
        .ctx()
        .animate_bool_with_time(res.id.with(1), res.hovered(), 0.11);
    let down =
        ui.ctx()
            .animate_bool_with_time(res.id.with(2), res.is_pointer_button_down_on(), 0.07);
    let r = r.shrink(down * 1.5);
    let p = ui.painter();
    let col = if active { CARD } else { INK };
    p.rect_filled(
        r,
        15,
        if active {
            GREEN
        } else {
            Color32::from_black_alpha((hover * 17.) as u8)
        },
    );
    if active {
        p.rect_filled(r, 15, Color32::from_white_alpha((hover * 25.) as u8));
    }
    if res.has_focus() {
        p.rect_stroke(r, 15, (1., LINE), StrokeKind::Inside);
    }
    if title.is_empty() {
        icon(p, r.center(), ic, 17., col);
    } else if ic.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(14.),
            col,
        );
    } else {
        icon(p, r.left_center() + vec2(18., 0.), ic, 16., col);
        text(p, r.left_center() + vec2(33., 0.), title, 14., col, true);
    }
    let clicked = res.clicked();
    if !tip.is_empty() {
        res.on_hover_text(tip);
    }
    clicked
}
#[derive(Serialize, Deserialize, Clone, Default)]
struct Item {
    #[serde(default)]
    label: String,
    #[serde(default)]
    tint: usize,
    #[serde(default)]
    font: usize,
    #[serde(default)]
    monitor: bool,
    id: u64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    kind: usize,
    folder: String,
    body: String,
    lines: Vec<Vec<[f32; 2]>>,
}
const SKETCH: usize = 4;
const NOTE: usize = 5;
impl Item {
    fn name(&self) -> &str {
        if !self.label.is_empty() {
            return &self.label;
        }
        if self.kind == 3 && workspace::split(&self.folder).is_some() {
            return "Bash";
        }
        match self.kind {
            SKETCH => "Sketch",
            NOTE => "Note",
            IMAGE => "Image",
            k => NAMES[k],
        }
    }
    fn new(id: u64, k: usize, x: f32, y: f32, folder: String) -> Self {
        let (w, h) = match k {
            NOTE => (238., 190.),
            SKETCH => (465., 338.),
            _ => (600., 412.),
        };
        Self {
            id,
            x,
            y,
            w,
            h,
            kind: k,
            folder,
            ..Default::default()
        }
    }
    fn image(&self) -> Result<Vec<u8>, String> {
        if self.lines.iter().all(|s| s.is_empty()) {
            return Err("Draw on the sketch before linking it.".into());
        }
        let mut pix = tiny_skia::Pixmap::new((self.w * 2.) as u32, ((self.h - 38.) * 2.) as u32)
            .ok_or("Invalid sketch size")?;
        pix.fill(tiny_skia::Color::from_rgba8(255, 251, 236, 255));
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(51, 51, 39, 255);
        let pen = tiny_skia::Stroke {
            width: 4.5,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        for line in &self.lines {
            if line.is_empty() {
                continue;
            }
            let mut path = tiny_skia::PathBuilder::new();
            path.move_to(line[0][0] * 2., line[0][1] * 2.);
            path.line_to(line[0][0] * 2. + 0.1, line[0][1] * 2.);
            for pt in line.iter().skip(1) {
                path.line_to(pt[0] * 2., pt[1] * 2.);
            }
            if let Some(path) = path.finish() {
                pix.stroke_path(&path, &paint, &pen, tiny_skia::Transform::identity(), None);
            }
        }
        pix.encode_png().map_err(|e| e.to_string())
    }
}
#[derive(Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    library: Library,
    items: Vec<Item>,
    links: Vec<(u64, u64)>,
    next: u64,
    folder: String,
}
impl Default for Book {
    fn default() -> Self {
        let folder = format!("{ROOT}/data/Projects/Sketchbook");
        Self {
            library: Library::default(),
            items: vec![
                Item::new(1, SKETCH, -390., -152., folder.clone()),
                Item {
                    body: "Draw on the sheet, then open an agent. Use Link to connect the two."
                        .into(),
                    ..Item::new(2, NOTE, 114., -114., folder.clone())
                },
            ],
            links: vec![],
            next: 3,
            folder,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Create(bool),
    Add,
    Close(u64),
    Send(u64, u64),
    Quit,
}
struct App {
    setup: workspace::Setup,
    lib: Browser,
    data: Book,
    terms: HashMap<u64, Terminal>,
    drafts: HashMap<u64, String>,
    focus: Option<u64>,
    chosen: usize,
    tool: usize,
    source: Option<u64>,
    dialog: Option<Dialog>,
    pan: Vec2,
    z: f32,
    dirty: bool,
    notice: String,
    task: String,
    texture: TextureHandle,
    path: PathBuf,
    allow_exit: bool,
    shot: String,
    frames: u32,
    pending: Option<(u64, f64)>,
    _lock: Option<fs::File>,
}
fn grain(ctx: &Context) -> TextureHandle {
    let mut pix = Vec::new();
    let mut seed = 35u32;
    for y in 0..384 {
        for x in 0..384 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (seed >> 29) as i16 - 4
                + if y % 29 == 4 && (x / 5) % 7 == 0 {
                    -6
                } else {
                    0
                };
            pix.push(Color32::from_rgb(
                (245 + n) as u8,
                (235 + n) as u8,
                (204 + n) as u8,
            ));
        }
    }
    ctx.load_texture(
        "cotton",
        ColorImage {
            size: [384, 384],
            pixels: pix,
        },
        TextureOptions {
            wrap_mode: TextureWrapMode::Repeat,
            ..TextureOptions::LINEAR
        },
    )
}
fn sketch(p: &Painter, item: &Item, r: Rect, z: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    for line in &item.lines {
        if let Some(pt) = line.first() {
            p.circle_filled(r.min + Vec2::from(*pt) * z, 1.15 * z, INK);
        }
        p.add(Shape::line(
            line.iter().map(|a| r.min + Vec2::from(*a) * z).collect(),
            (2.25 * z, INK),
        ));
    }
}
fn connect(p: &Painter, a: Rect, b: Rect) {
    let delta = b.center() - a.center();
    let horizontal = delta.x.abs() > delta.y.abs();
    let u = if horizontal {
        vec2(delta.x.signum(), 0.)
    } else {
        vec2(0., delta.y.signum())
    };
    let s = a.center() + u * a.size() * 0.5;
    let e = b.center() - u * b.size() * 0.5;
    let d = u * (e.distance(s) * 0.42);
    p.add(Shape::line(
        (0..=40)
            .map(|i| {
                let t = i as f32 / 40.;
                s + (e - s) * t * t * (3. - 2. * t) + d * 3. * t * (1. - t) * (1. - 2. * t)
            })
            .collect(),
        (2., GREEN),
    ));
    p.circle_filled(s, 4., GREEN);
    for n in [-1., 1.] {
        p.line_segment([e, e - u * 10. + u.rot90() * n * 6.], (2., GREEN));
    }
}
impl App {
    fn save_board(&mut self) {
        if !self.dirty || !self.shot.is_empty() {
            return;
        }
        let tmp = self.path.with_extension("tmp");
        match fs::write(&tmp, serde_json::to_vec(&self.data).unwrap())
            .and_then(|_| fs::rename(tmp, &self.path))
        {
            Ok(()) => self.dirty = false,
            Err(e) => self.notice = format!("Save failed: {e}"),
        }
    }
    fn find(&self, id: u64) -> &Item {
        self.data.items.iter().find(|v| v.id == id).unwrap()
    }
    fn reset(&mut self) {
        self.source = None;
        self.focus = None;
        self.notice.clear();
        self.tool = 0;
    }
    fn add(&mut self, k: usize, ctx: &Context) -> Result<(), String> {
        let id = self.data.next;
        let mut item = Item::new(id, k, 0., 0., self.data.folder.clone());
        if k < SKETCH {
            let startup = if self.dialog == Some(Dialog::Add) {
                item.folder = self.setup.path()?;
                item.label = self.setup.label.trim().chars().take(40).collect();
                item.tint = self.setup.tint;
                item.font = self.setup.font;
                item.monitor = self.setup.monitor;
                if k == 3 {
                    self.setup.shell.as_str()
                } else {
                    ""
                }
            } else {
                ""
            };
            let term = Terminal::open(k, Path::new(&item.folder), ctx.clone(), false, startup)?;
            if self.dialog == Some(Dialog::Add) && k < 3 && !self.setup.draft.is_empty() {
                self.drafts.insert(id, self.setup.draft.clone());
            }
            self.terms.insert(id, term);
        }
        self.reset();
        self.data.next += 1;
        item.x = self
            .data
            .items
            .iter()
            .map(|v| v.x + v.w + 55.)
            .reduce(f32::max)
            .unwrap_or(-item.w / 2.);
        item.y = -item.h / 2.;
        if k < SKETCH {
            self.focus = Some(id);
            if let Some(sheet) = self.data.items.iter().rev().find(|v| v.kind == SKETCH) {
                item.x = sheet.x + sheet.w + 72.;
                for o in &mut self.data.items {
                    if o.x >= item.x - 40. {
                        if o.kind == NOTE {
                            o.x = item.x - 308.;
                            o.y = 210.;
                        } else {
                            o.y += item.h + 45.;
                        }
                    }
                }
            }
        }
        self.data.items.push(item);
        self.fit(ctx.screen_rect());
        self.dirty = true;
        self.dialog = None;
        if k == SKETCH {
            self.tool = 1
        }
        Ok(())
    }
    fn fit(&mut self, r: Rect) {
        let r = self.viewport(r);
        let mut b = Rect::NOTHING;
        for i in &self.data.items {
            b = b.union(rr(i.x, i.y, i.w, i.h));
        }
        if b.is_positive() {
            self.z = ((r.width() - 90.) / b.width())
                .min((r.height() - 175.) / b.height())
                .clamp(0.28, 1.1);
            self.pan = -b.center().to_vec2() * self.z;
        } else {
            self.pan = Vec2::ZERO;
            self.z = 1.;
        }
    }
    fn board(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let p = ui.painter().clone();
        let view = self.viewport(r);
        let center = view.center() - vec2(0., 14.);
        let work = rr(view.left(), 58., view.width(), r.height() - 58.);
        let bg = ui.interact(work, Id::new("paper"), Sense::click_and_drag());
        let pointer = ctx.pointer_hover_pos().unwrap_or_default();
        let dock = Rect::from_center_size(pos2(view.center().x, r.bottom() - 53.), vec2(436., 56.));
        let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
        let old_origin = center + self.pan;
        let hit = self
            .data
            .items
            .iter()
            .rev()
            .find(|o| {
                Rect::from_min_size(
                    old_origin + vec2(o.x, o.y) * self.z,
                    vec2(o.w, o.h) * self.z,
                )
                .contains(pointer)
            })
            .map(|o| o.id);
        let inside = hit.is_some_and(|id| self.terms.contains_key(&id));
        if self.dialog.is_none()
            && work.contains(pointer)
            && (!inside || ctx.input(|i| i.modifiers.ctrl))
        {
            let z =
                (self.z * (scroll * 0.002).exp() * ctx.input(|i| i.zoom_delta())).clamp(0.28, 2.0);
            self.pan += (pointer - old_origin) * (1. - z / self.z);
            self.z = z;
        }
        if bg.dragged() {
            self.pan += bg.drag_delta()
        }
        if bg.clicked() {
            self.focus = None;
            self.source = None;
        }
        let origin = center + self.pan;
        let z = self.z;
        p.image(
            self.texture.id(),
            r,
            Rect::from_min_size(Pos2::ZERO, r.size() / 384.),
            Color32::WHITE,
        );
        let gap = 23. * z.max(0.65);
        for i in 0..=(r.width() / gap) as i32 {
            for j in 0..=(r.height() / gap) as i32 {
                p.circle_filled(
                    pos2(
                        origin.x.rem_euclid(gap) + i as f32 * gap,
                        origin.y.rem_euclid(gap) + j as f32 * gap,
                    ),
                    0.8,
                    Color32::from_black_alpha(39),
                );
            }
        }
        let rects: HashMap<_, _> = self
            .data
            .items
            .iter()
            .map(|o| {
                (
                    o.id,
                    Rect::from_min_size(origin + vec2(o.x, o.y) * z, vec2(o.w, o.h) * z),
                )
            })
            .collect();
        for &(a, b) in &self.data.links {
            connect(&p, rects[&a], rects[&b]);
        }
        if let Some(id) = self.source {
            p.line_segment([rects[&id].center(), pointer], (1.7, GREEN));
        }
        let mut link = None;
        let mut resume = None;
        let mut raise = None;
        let mut undo = None;
        let mut message = None;
        let cp = p.with_clip_rect(work);
        for o in &mut self.data.items {
            let id = o.id;
            let area = rects[&id];
            if !work.intersects(area) {
                continue;
            }
            let head = Rect::from_min_size(area.min, vec2(area.width(), 38. * z));
            let body = Rect::from_min_max(head.left_bottom(), area.max);
            let term = o.kind < SKETCH;
            let note = o.kind == NOTE;
            let focus = self.focus == Some(id);
            let color = if note {
                Color32::from_rgb(255, 226, 139)
            } else {
                CARD
            };
            surface(
                &cp,
                area,
                (14. * z) as u8,
                color,
                if focus || self.source == Some(id) {
                    GREEN
                } else {
                    LINE
                },
            );
            if term {
                cp.rect_filled(
                    body.shrink(1.),
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 11,
                        se: 11,
                    },
                    terminal::DARK,
                );
            }
            let active = hit == Some(id) && !dock.contains(pointer) && work.contains(pointer);
            let top = ui
                .interact(
                    Rect::from_min_max(head.min, head.max - vec2(74. * z, 0.)),
                    Id::new(("drag", id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            if top.dragged() && self.tool != 2 {
                o.x += top.drag_delta().x / z;
                o.y += top.drag_delta().y / z;
                self.dirty = true;
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                raise = Some(id)
            }
            if top.clicked() && self.tool != 2 {
                self.focus = Some(id);
                raise = Some(id)
            }
            icon(
                &cp,
                head.left_center() + vec2(21. * z, 0.),
                if term {
                    "square-terminal"
                } else if o.kind == IMAGE {
                    "image"
                } else if note {
                    "sticky-note"
                } else {
                    "notebook-pen"
                },
                17. * z,
                INK,
            );
            text(
                &cp,
                head.left_center() + vec2(39. * z, 0.),
                &short(o.name(), 12),
                15. * z,
                INK,
                true,
            );
            if term {
                let live = self.terms.get(&id).is_some_and(|t| !t.ended);
                let tint = workspace::TINT[o.tint.min(4)];
                cp.line_segment(
                    [
                        head.left_bottom() + vec2(4., -1.),
                        head.right_bottom() - vec2(4., 1.),
                    ],
                    (2., tint),
                );
                if live && o.monitor && self.terms[&id].active() {
                    cp.circle_filled(head.right_center() - vec2(50. * z, 0.), 4., tint);
                    ctx.request_repaint_after(std::time::Duration::from_millis(320));
                }
                let title = if live {
                    Path::new(&o.folder)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string()
                } else {
                    "Stopped".into()
                };
                text(
                    &cp,
                    head.left_center() + vec2(137. * z, 0.),
                    &short(
                        &format!(
                            "{}  /  {title}",
                            if workspace::split(&o.folder).is_some() {
                                "WSL"
                            } else {
                                "Local"
                            }
                        ),
                        ((o.w - 205.) / 7.) as usize,
                    ),
                    12. * z,
                    SOFT,
                    false,
                );
            }
            if o.kind == IMAGE {
                if let Some(img) = self.lib.images.get(&id) {
                    fit_image(&cp, img, body.shrink(5. * z))
                } else {
                    text(&cp, body.center(), "Unavailable", 12., SOFT, false);
                }
            }
            if o.kind == SKETCH {
                cp.line_segment([head.left_bottom(), head.right_bottom()], (1., LINE));
                sketch(&cp, o, body, z);
                if o.lines.is_empty() {
                    let at = body.center();
                    icon(&cp, at - vec2(0., 25. * z), "pencil", 22. * z, SOFT);
                    cp.text(
                        at + vec2(0., 10. * z),
                        Align2::CENTER_CENTER,
                        "Draw your prototype here",
                        FontId::proportional(15. * z),
                        SOFT,
                    );
                }
            }
            if self.tool == 2 {
                let choice = ui
                    .interact(area.intersect(work), Id::new(("link", id)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if choice.hovered() {
                    cp.rect_stroke(area, 12, (2., GREEN), StrokeKind::Inside);
                }
                if choice.clicked() {
                    link = Some(id)
                }
                if let Some(t) = self.terms.get_mut(&id) {
                    t.paint(&cp, body.shrink(10. * z), z, false, 0.)
                }
                if note {
                    let g = cp.layout(
                        o.body.clone(),
                        FontId::proportional(15. * z),
                        INK,
                        body.width() - 24. * z,
                    );
                    cp.galley(body.min + vec2(12., 12.) * z, g, INK);
                }
                continue;
            }
            if o.kind == IMAGE {
                if ui
                    .interact(body.intersect(work), Id::new(("photo", id)), Sense::click())
                    .clicked()
                {
                    self.focus = Some(id);
                    raise = Some(id);
                }
            } else if note {
                let edit = ui.put(
                    body.shrink(12. * z),
                    TextEdit::multiline(&mut o.body)
                        .font(FontId::proportional(15. * z))
                        .frame(false)
                        .text_color(INK)
                        .hint_text("Write a note…"),
                );
                if edit.changed() {
                    self.dirty = true;
                }
                if edit.has_focus() {
                    self.focus = None;
                }
            } else if term {
                let ai = o.kind < 3 && self.terms.get(&id).is_some_and(|t| !t.ended);
                let screen = if ai {
                    Rect::from_min_max(body.min, body.max - vec2(0., 46. * z))
                } else {
                    body
                };
                let content = ui
                    .interact(
                        screen.intersect(work),
                        Id::new(("term", id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::Text);
                if content.clicked() {
                    self.focus = Some(id);
                    raise = Some(id);
                }
                if let Some(t) = self.terms.get_mut(&id) {
                    t.paint(
                        &cp,
                        screen.shrink(11. * z),
                        z * (1. + o.font.min(2) as f32 * 0.15),
                        focus,
                        if active && !ctx.input(|i| i.modifiers.ctrl) {
                            scroll
                        } else {
                            0.
                        },
                    );
                }
                if ai {
                    let draft = self.drafts.entry(id).or_default();
                    let bar = Rect::from_min_max(
                        screen.left_bottom() + vec2(8. * z, 0.),
                        body.max - vec2(23. * z, 8. * z),
                    );
                    cp.rect_filled(bar, 11, CARD);
                    let response = ui.put(
                        Rect::from_min_max(bar.min + vec2(10., 2.), bar.max - vec2(44., 2.)),
                        TextEdit::singleline(draft)
                            .id_salt(("chat", id))
                            .font(FontId::proportional(14. * z.max(0.83)))
                            .frame(false)
                            .text_color(INK)
                            .hint_text(format!("Message {}…", NAMES[o.kind])),
                    );
                    if response.has_focus() {
                        self.focus = None;
                    }
                    let enter = response.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
                    if (btn(
                        ui,
                        Rect::from_center_size(
                            bar.right_center() - vec2(19., 0.),
                            vec2(30., 30. * z.min(1.)),
                        ),
                        "arrow-up",
                        "",
                        "Send to current CLI prompt",
                        true,
                    ) || enter)
                        && !draft.trim().is_empty()
                        && self.pending.is_none()
                    {
                        message = Some((id, draft.clone()));
                    }
                }
                if self.terms.get(&id).is_none_or(|t| t.ended) {
                    if btn(
                        ui,
                        Rect::from_center_size(body.center(), vec2(130., 36.)),
                        "play",
                        "Start session",
                        "New process",
                        true,
                    ) {
                        resume = Some(id)
                    }
                }
            } else {
                let draw = ui
                    .interact(
                        body.intersect(work),
                        Id::new(("draw", id)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Crosshair);
                if draw.drag_started() || draw.clicked() {
                    self.focus = Some(id);
                    o.lines.push(vec![]);
                    self.dirty = true;
                    if let Some(pt) = ctx.input(|i| i.pointer.press_origin()) {
                        o.lines
                            .last_mut()
                            .unwrap()
                            .push(((body.clamp(pt) - body.min) / z).into());
                    }
                }
                if (draw.dragged() || draw.clicked() || draw.drag_stopped()) && !o.lines.is_empty()
                {
                    let pt = (body.clamp(pointer) - body.min) / z;
                    let line = o.lines.last_mut().unwrap();
                    if line
                        .last()
                        .is_none_or(|v| (Vec2::from(*v) - pt).length() > 0.6)
                    {
                        line.push(pt.into());
                    }
                    self.dirty = true;
                    ctx.request_repaint();
                }
                if btn(
                    ui,
                    rr(
                        head.right() - 66. * z,
                        head.top() + 4. * z,
                        28. * z,
                        29. * z,
                    ),
                    "undo-2",
                    "",
                    "Undo stroke",
                    false,
                ) {
                    undo = Some(id)
                }
            }
            if btn(
                ui,
                rr(
                    head.right() - 34. * z,
                    head.top() + 4. * z,
                    28. * z,
                    29. * z,
                ),
                "x",
                "",
                "Close",
                false,
            ) {
                self.notice.clear();
                self.dialog = Some(Dialog::Close(id));
            }
            let corner = Rect::from_min_size(area.max - vec2(25., 25.), vec2(25., 25.));
            icon(
                &cp,
                corner.center(),
                "move-diagonal-2",
                13.,
                if term { LINE } else { SOFT },
            );
            let resize = ui
                .interact(corner, Id::new(("resize", id)), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeNwSe);
            if resize.dragged() && !resize.drag_started() {
                let d = resize.drag_delta() / z;
                let (mut mw, mut mh): (f32, f32) = if term { (380., 204.) } else { (214., 150.) };
                for pt in o.lines.iter().flatten() {
                    mw = mw.max(pt[0] + 4.);
                    mh = mh.max(pt[1] + 42.);
                }
                o.w = (o.w + d.x).clamp(mw, 2400.);
                o.h = (o.h + d.y).clamp(mh, 1800.);
                self.dirty = true;
            }
        }
        if let Some((id, s)) = message {
            if !self.data.connected(id).is_empty() {
                self.review(id);
                self.task = s;
            } else {
                match self.terms[&id].paste(&s) {
                    Ok(()) => {
                        self.pending = Some((id, ctx.input(|i| i.time) + 0.32));
                        self.focus = Some(id);
                        self.drafts.remove(&id);
                        ctx.request_repaint();
                    }
                    Err(e) => self.notice = e,
                }
            }
        }
        if let Some(id) = raise {
            let i = self.data.items.iter().position(|t| t.id == id).unwrap();
            let v = self.data.items.remove(i);
            self.data.items.push(v);
        }
        if let Some(id) = undo {
            self.data
                .items
                .iter_mut()
                .find(|i| i.id == id)
                .unwrap()
                .lines
                .pop();
            self.dirty = true;
        }
        if let Some(id) = link {
            self.choose_link(id)
        }
        if let Some(id) = resume {
            let o = self.find(id);
            match Terminal::spawn(o.kind, Path::new(&o.folder), ctx.clone(), false) {
                Ok(t) => {
                    self.terms.insert(id, t);
                    self.focus = Some(id)
                }
                Err(e) => self.notice = e,
            }
        }
        p.rect_filled(rr(0., 0., r.width(), 58.), 0, CARD);
        p.line_segment([pos2(0., 58.), pos2(r.width(), 58.)], (1., LINE));
        icon(&p, pos2(32., 29.), "layers", 22., GREEN);
        text(&p, pos2(53., 28.), "Folio", 22., INK, true);
        icon(&p, pos2(125., 30.), "chevron-right", 15., SOFT);
        text(
            &p,
            pos2(149., 30.),
            &short(&self.data.library.project, 15),
            15.,
            SOFT,
            false,
        );
        if btn(
            ui,
            rr(r.width() - 157., 11., 139., 36.),
            "plus",
            "New terminal",
            "Open agent picker",
            true,
        ) {
            self.open_setup(false);
        }
        let (env, location) = if let Some((d, path)) = workspace::split(&self.data.folder) {
            (format!("WSL · {d}"), path)
        } else {
            ("Windows".into(), self.data.folder.clone())
        };
        if btn(
            ui,
            rr(330., 11., (r.width() - 510.).min(300.), 36.),
            "folder-open",
            &short(
                &format!(
                    "{}  /  {}",
                    env,
                    location.rsplit(['/', char::from(92)]).next().unwrap_or("")
                ),
                30,
            ),
            &format!("Project folder: {location}"),
            false,
        ) {
            self.open_setup(true);
        }
        let zoom = rr(view.right() - 166., 74., 148., 38.);
        surface(&p, zoom, 18, CARD, LINE);
        if btn(
            ui,
            rr(zoom.left() + 3., 77., 32., 32.),
            "minus",
            "",
            "Zoom out",
            false,
        ) {
            self.z = (self.z / 1.12).max(0.28)
        }
        if btn(
            ui,
            rr(zoom.left() + 36., 77., 74., 32.),
            "",
            &format!("{}%", (z * 100.).round()),
            "Fit canvas",
            false,
        ) {
            self.fit(r)
        }
        if btn(
            ui,
            rr(zoom.right() - 35., 77., 32., 32.),
            "plus",
            "",
            "Zoom in",
            false,
        ) {
            self.z = (self.z * 1.12).min(2.)
        }
        surface(&p, dock, 28, CARD, LINE);
        for (idx, (ic, tip)) in [
            ("mouse-pointer-2", "Move by title bar"),
            ("pencil", "Draw on a sketch"),
            ("link-2", "Link two items · repeat to remove"),
            ("notebook-pen", "New sketch"),
            ("sticky-note", "New note"),
            ("image-plus", "Import screenshots"),
            ("expand", "Fit canvas"),
        ]
        .iter()
        .enumerate()
        {
            if btn(
                ui,
                rr(
                    dock.left() + 9. + 44. * idx as f32,
                    dock.top() + 8.,
                    40.,
                    40.,
                ),
                ic,
                "",
                tip,
                idx == self.tool,
            ) {
                self.reset();
                match idx {
                    0..=2 => {
                        self.tool = idx;
                        if idx == 2 {
                            self.notice = "Choose two items · repeat a pair to unlink".into()
                        }
                        if idx == 1 {
                            self.notice = "Draw inside a sketch sheet".into()
                        }
                    }
                    3 => {
                        let _ = self.add(SKETCH, ctx);
                    }
                    4 => {
                        let _ = self.add(NOTE, ctx);
                    }
                    5 => self.pick(ctx),
                    _ => self.fit(r),
                }
            }
        }
        if btn(
            ui,
            rr(dock.right() - 110., dock.top() + 8., 101., 40.),
            "square-terminal",
            "Agent",
            "New terminal",
            true,
        ) {
            self.reset();
            self.open_setup(false);
        }
        if !self.notice.is_empty() {
            let n = Rect::from_center_size(dock.center() - vec2(0., 53.), vec2(485., 32.));
            p.rect_filled(n, 14, CARD);
            p.text(
                n.center(),
                Align2::CENTER_CENTER,
                self.notice.chars().take(72).collect::<String>(),
                FontId::proportional(13.),
                INK,
            );
        }
    }
    fn modal(&mut self, ctx: &Context, r: Rect, d: Dialog, time: f64) {
        if d == Dialog::Add {
            self.setup_modal(ctx, r);
            return;
        }
        let size = vec2(
            472.,
            match d {
                Dialog::Add => 348.,
                Dialog::Send(..) => 472.,
                Dialog::Create(_) => 247.,
                _ => 197.,
            },
        );
        let boxr = Rect::from_center_size(r.center(), size);
        let veil = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("shade")));
        veil.rect_filled(r, 0, Color32::from_black_alpha(94));
        Area::new(Id::new("dialog"))
            .order(Order::Foreground)
            .fixed_pos(boxr.min)
            .movable(false)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let root = ui.min_rect().min;
                let pos = |x, y| root + vec2(x, y);
                let field = |x, y, w, h| Rect::from_min_size(pos(x, y), vec2(w, h));
                let p = ui.painter().clone();
                surface(&p, field(0., 0., size.x, size.y), 22, CARD, LINE);
                let cancel = btn(ui, field(413., 16., 36., 36.), "x", "", "Cancel", false)
                    || ctx.input(|i| i.key_pressed(Key::Escape));
                if cancel {
                    self.dialog = None;
                    self.reset();
                    return;
                }
                let bottom = size.y - 62.;
                let ok;
                match d {
                    Dialog::Add => unreachable!(),
                    Dialog::Send(_, b) => {
                        self.preview(ui, root, b);
                        ok = "Send context";
                    }
                    Dialog::Create(folder) => {
                        text(
                            &p,
                            pos(24., 34.),
                            if folder { "New folder" } else { "New project" },
                            21.,
                            INK,
                            true,
                        );
                        text(
                            &p,
                            pos(24., 82.),
                            if folder {
                                "Folder name"
                            } else {
                                "Project name"
                            },
                            14.,
                            SOFT,
                            false,
                        );
                        ui.put(
                            field(24., 101., 421., 39.),
                            TextEdit::singleline(&mut self.lib.edit).margin(9.),
                        );
                        if !folder {
                            text(
                                &p,
                                pos(24., 155.),
                                &format!("In {}", self.lib.group),
                                13.,
                                SOFT,
                                false,
                            );
                        }
                        ok = if folder {
                            "Create folder"
                        } else {
                            "Create project"
                        };
                    }
                    Dialog::Close(id) => {
                        text(
                            &p,
                            pos(24., 38.),
                            &format!("Remove {}?", self.find(id).name()),
                            21.,
                            INK,
                            true,
                        );
                        text(
                            &p,
                            pos(24., 85.),
                            if self.find(id).kind < 4 {
                                "This ends the live process and removes this terminal."
                            } else {
                                "This removes the sheet and its links from this board."
                            },
                            15.,
                            SOFT,
                            false,
                        );
                        ok = "Remove";
                    }
                    Dialog::Quit => {
                        text(&p, pos(24., 38.), "End live sessions?", 21., INK, true);
                        text(
                            &p,
                            pos(24., 85.),
                            "The layout is saved. Running processes will stop.",
                            15.,
                            SOFT,
                            false,
                        );
                        ok = "End sessions";
                    }
                }
                if !self.notice.is_empty() {
                    text(
                        &p,
                        pos(24., bottom - 14.),
                        &self.notice.chars().take(65).collect::<String>(),
                        12.,
                        Color32::DARK_RED,
                        false,
                    );
                }
                if btn(
                    ui,
                    field(181., bottom, 108., 38.),
                    "",
                    if matches!(d, Dialog::Send(..)) {
                        "Keep links"
                    } else {
                        "Cancel"
                    },
                    "",
                    false,
                ) {
                    self.dialog = None;
                    self.reset();
                }
                if btn(ui, field(295., bottom, 151., 38.), "", ok, "", true) {
                    let result = match d {
                        Dialog::Add => unreachable!(),
                        Dialog::Create(folder) => self.create(folder, ctx),
                        Dialog::Send(a, b) => self.send_image(a, b, time),
                        Dialog::Close(id) => {
                            self.terms.remove(&id);
                            self.drafts.remove(&id);
                            self.data.items.retain(|o| o.id != id);
                            self.data.links.retain(|&(a, b)| a != id && b != id);
                            self.reset();
                            self.dirty = true;
                            self.dialog = None;
                            Ok(())
                        }
                        Dialog::Quit => {
                            self.allow_exit = true;
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                            Ok(())
                        }
                    };
                    if let Err(e) = result {
                        self.notice = e;
                    }
                }
            });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let time = ctx.input(|i| i.time);
        let r = ctx.screen_rect();
        if self.frames == 0 {
            self.fit(r);
            self.frames = 1;
        }

        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_exit
            && self.shot.is_empty()
            && self.terms.values().any(|t| !t.ended)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Quit);
            self.notice.clear();
        }
        if let Some((id, when)) = self.pending {
            if time >= when {
                self.pending = None;
                if let Some(t) = self.terms.get(&id) {
                    self.notice = match t.send(b"\r") {
                        Ok(()) => "Sent to the terminal. Check the agent response.".into(),
                        Err(e) => e,
                    };
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(45));
            }
        }
        let modal = self.dialog.is_some();
        if !modal {
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            if !dropped.is_empty() {
                self.files(ctx, dropped);
            }
            if self.focus.is_none_or(|id| !self.terms.contains_key(&id))
                && !ctx.wants_keyboard_input()
                && ctx.input(|i| {
                    i.events.iter().any(|e| matches!(e, Event::Paste(_)))
                        || i.modifiers.ctrl && i.key_pressed(Key::V)
                })
            {
                self.paste_image(ctx, false);
            }
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(PAPER))
            .show(ctx, |ui| {
                if modal {
                    ui.disable();
                }
                self.board(ui, r, ctx);
                self.sidebar(ui, r, ctx);
            });
        if let Some(d) = self.dialog {
            self.modal(ctx, r, d, time)
        } else if !modal && self.pending.is_none() {
            if let Some(t) = self
                .focus
                .and_then(|id| self.terms.get(&id))
                .filter(|t| !t.ended)
            {
                if let Err(e) = t.keyboard(ctx) {
                    self.notice = e;
                }
            } else if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.reset();
            }
        }
        if self.dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.save_board()
        }
        if !self.shot.is_empty() {
            self.frames += 1;
            ctx.request_repaint();
            if self.frames == 145 {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
            }
            for event in ctx.input(|i| i.events.clone()) {
                if let Event::Screenshot { image, .. } = event {
                    let mut enc = png::Encoder::new(
                        fs::File::create(format!("{ROOT}/build/{}.png", self.shot)).unwrap(),
                        image.size[0] as u32,
                        image.size[1] as u32,
                    );
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(png::BitDepth::Eight);
                    enc.write_header()
                        .unwrap()
                        .write_image_data(
                            &image
                                .pixels
                                .iter()
                                .flat_map(|c| c.to_array())
                                .collect::<Vec<_>>(),
                        )
                        .unwrap();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save_board();
    }
}
fn main() -> eframe::Result {
    let shot = std::env::args()
        .nth(1)
        .filter(|s| {
            matches!(
                s.as_str(),
                "paper" | "picker" | "shell" | "links" | "bundle"
            )
        })
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1220., 770.])
            .with_min_inner_size([820., 580.]),
        ..Default::default()
    };
    eframe::run_native(
        "Folio Workspace",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            let mut fonts = FontDefinitions::default();
            for (name, family, file) in [
                ("body", FontFamily::Proportional, "segoeui"),
                ("bold", FontFamily::Name("bold".into()), "seguisb"),
                ("code", FontFamily::Monospace, "consola"),
            ] {
                let mut list = fonts.families[&if name == "code" {
                    FontFamily::Monospace
                } else {
                    FontFamily::Proportional
                }]
                    .clone();
                if let Ok(bytes) = fs::read(format!("C:/Windows/Fonts/{file}.ttf")) {
                    fonts
                        .font_data
                        .insert(name.into(), FontData::from_owned(bytes).into());
                    list.insert(0, name.into());
                }
                fonts.families.insert(family, list);
            }
            fonts.font_data.insert(
                "lucide".into(),
                FontData::from_static(include_bytes!("../assets/lucide.ttf")).into(),
            );
            fonts
                .families
                .insert(FontFamily::Name("lucide".into()), vec!["lucide".into()]);
            ctx.set_fonts(fonts);
            let mut style = Visuals::light();
            style.extreme_bg_color = PAPER;
            style.selection.bg_fill = Color32::from_rgb(178, 209, 185);
            style.override_text_color = Some(INK);
            ctx.set_visuals(style);
            let path = PathBuf::from(ROOT).join("data/library.json");
            let mut data = Book::default();
            fs::create_dir_all(&data.folder)?;
            let lock = if shot.is_empty() {
                use std::os::windows::fs::OpenOptionsExt;
                let lock = fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(false)
                    .share_mode(0)
                    .open(path.with_extension("lock")).map_err(|e|{rfd::MessageDialog::new().set_title("Folio is already open").set_description("Close the previous Folio window first. Your saved projects will be available here.").show();e})?;
                let source = if path.exists() {
                    path.clone()
                } else {
                    path.with_file_name("paper.json")
                };
                if source.exists() {
                    data = serde_json::from_slice(&fs::read(source)?)?;
                }
                Some(lock)
            } else {
                None
            };
            data.init();
            let bind = path.with_file_name("bind-project.json");
            let changed = shot.is_empty() && workspace::apply_binding(&mut data, &bind)?;
            let migrate = shot.is_empty() && (!path.exists() || changed);
            let mut app = App {
                lib: Browser::default(),
                setup: workspace::Setup::default(),
                data,
                path,
                texture: grain(ctx),
                terms: HashMap::new(),
                drafts: HashMap::new(),
                focus: None,
                chosen: 0,
                tool: 0,
                source: None,
                dialog: None,
                pan: Vec2::ZERO,
                z: 1.,
                dirty: migrate,
                notice: String::new(),
                task: "Use all linked references and notes for the current task.".into(),
                allow_exit: false,
                shot,
                frames: 0,
                pending: None,
                _lock: lock,
            };
            if changed {
                app.save_board();
                if !app.dirty {
                    let _ = fs::rename(&bind, bind.with_extension("applied"));
                }
            }
            app.load_images(ctx);
            if matches!(app.shot.as_str(), "links" | "bundle") {
                app.data.library.right = app.shot == "bundle";
                app.data.library.project = "Navigation study".into();
                app.data.items.clear();
                let folder = app.data.folder.clone();
                let mut note = Item::new(1, NOTE, -610., -72., folder.clone());
                note.body="Keep the same navigation bar across both layouts. Match the spacing in the first reference.".into();
                app.data.items.push(note);
                for (id, source, y) in [(2, "picker", -340.), (3, "paper", 24.)] {
                    let mut item = Item::new(id, IMAGE, -275., y, folder.clone());
                    item.body = format!("Reference {id}.png");
                    item.w = 430.;
                    item.h = 315.;
                    let img =
                        image::open(Path::new(ROOT).join(format!("build/{source}.png"))).unwrap();
                    app.lib.images.insert(id, context::texture(ctx, img));
                    app.data.items.push(item);
                }
                let mut agent = Item::new(4, 1, 270., -147., folder);
                agent.w = 430.;
                agent.h = 300.;
                app.data.items.push(agent);
                app.data.links = vec![(1, 2), (1, 3), (2, 4), (3, 4)];
                app.data.next = 5;
                if app.shot == "bundle" {
                    app.review(4);
                }
            }
            if app.shot == "picker" {
                if let Ok(raw) = fs::read(&app.path) {
                    if let Ok(mut saved) = serde_json::from_slice::<Book>(&raw) {
                        let _ = workspace::apply_binding(&mut saved, &bind);
                        app.data.folder = saved.folder;
                        app.data.library.project = saved.library.project;
                    }
                }

                app.open_setup(false);
            }
            if app.shot == "shell" {
                app.data.items.truncate(1);
                app.add(3, ctx).unwrap();
                app.terms[&3].send(b"Write-Output (41+1)\r").unwrap();
            }
            Ok(Box::new(app))
        }),
    )
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn linked_pixels() {
        let mut a = Item::new(1, SKETCH, 0., 0., String::new());
        assert!(a.image().is_err());
        a.lines.push(vec![[10., 10.], [90., 90.]]);
        let pix = tiny_skia::Pixmap::decode_png(&a.image().unwrap()).unwrap();
        assert_eq!(pix.width(), 930);
        assert_eq!(pix.pixel(32, 32).unwrap().red(), 51);
        assert_eq!(pix.pixel(280, 160).unwrap().red(), 255);
    }
}
#[cfg(test)]
#[test]
fn canvas_workflow() {
    let ctx = Context::default();
    let mut f = FontDefinitions::default();
    for name in ["bold", "lucide"] {
        f.families.insert(
            FontFamily::Name(name.into()),
            f.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(f);
    let path = Path::new(ROOT).join("build/qa-local");
    fs::create_dir_all(&path).unwrap();
    let mut app = App {
        lib: Browser::default(),
        setup: workspace::Setup::default(),
        data: Book::default(),
        path: path.join("test.json"),
        texture: grain(&ctx),
        terms: HashMap::new(),
        drafts: HashMap::new(),
        focus: None,
        chosen: 0,
        tool: 0,
        source: None,
        dialog: None,
        pan: Vec2::ZERO,
        z: 1.,
        dirty: false,
        notice: String::new(),
        task: "Only read this file".into(),
        allow_exit: false,
        shot: String::new(),
        frames: 0,
        pending: None,
        _lock: None,
    };
    app.data.init();
    app.data.library.hidden = true;
    app.data.items.truncate(1);
    app.data.folder = path.display().to_string();
    let r = rr(0., 0., 1220., 770.);
    let frame = |a: &mut App, events: Vec<Event>| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(r),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    if a.dialog.is_some() {
                        ui.disable();
                    }
                    a.board(ui, r, ctx);
                    a.sidebar(ui, r, ctx);
                });
                if let Some(d) = a.dialog {
                    a.modal(ctx, r, d, 1.)
                }
            },
        );
    };
    let click = |a: &mut App, pos: Pos2, end: Pos2| {
        frame(a, vec![]);
        frame(a, vec![]);
        for pressed in [true, false] {
            let pos = if pressed { pos } else { end };
            frame(
                a,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::default(),
                    },
                ],
            );
            if pressed && pos != end {
                frame(a, vec![Event::PointerMoved(end)]);
            }
        }
    };
    click(&mut app, pos2(294., 28.), pos2(294., 28.));
    assert!(!app.data.library.hidden);
    click(&mut app, pos2(124., 191.), pos2(124., 191.));
    click(&mut app, pos2(240., 84.), pos2(240., 84.));
    assert!(app.data.library.right);
    click(&mut app, pos2(294., 28.), pos2(294., 28.));
    assert!(app.data.library.hidden);
    click(&mut app, pos2(512., 325.), pos2(600., 387.));
    assert!(!app.find(1).lines.is_empty());
    click(&mut app, pos2(1133., 31.), pos2(1133., 31.));
    assert!(app.dialog == Some(Dialog::Add));
    click(&mut app, pos2(787., 225.), pos2(787., 225.));
    assert_eq!(app.chosen, 3);
    click(&mut app, pos2(824., 132.), pos2(824., 132.));
    assert!(app.terms.contains_key(&3), "{}", app.notice);
    let o = app.find(3);
    let corner =
        r.center() - vec2(0., 14.) + app.pan + vec2(o.x + o.w, o.y + o.h) * app.z - vec2(10., 10.);
    click(&mut app, corner, corner - vec2(66., 34.));
    assert!(app.find(3).w < 550.);
    let t = &app.terms[&3];
    t.send(b"$s=Read-Host; if($s.Contains('folio-sketch-')){Write-Output (70+11+1000)}\r")
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    // Substitute only the provider selector in this isolated test. PowerShell reads text without executing it.
    app.data.items.iter_mut().find(|v| v.id == 3).unwrap().kind = 1;
    app.choose_link(1);
    app.choose_link(3);
    assert!(matches!(app.dialog, Some(Dialog::Send(1, 3))));
    app.send_image(1, 3, 0.).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    app.terms[&3].send(b"\r").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(550));
    assert!(app.terms[&3].contains("1081"));
    assert!(app.data.links.contains(&(1, 3)));
    app.save_board();
    let restored: Book = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
    assert_eq!(restored.links, vec![(1, 3)]);
    let mut note = Item::new(4, NOTE, 0., 0., String::new());
    note.body = "Match navbar on every screen".into();
    app.data.items.push(note);
    app.data.next = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64;
    let first = app.data.next;
    for color in [20u8, 90, 160] {
        let img = image::RgbaImage::from_pixel(30, 20, image::Rgba([color, 11, 21, 255]));
        app.import(
            &ctx,
            image::DynamicImage::ImageRgba8(img),
            format!("Ref {color}"),
        )
        .unwrap();
    }
    let ids = [first, first + 1, first + 2];
    for image in ids {
        app.data.links.extend([(4, image), (image, 3)]);
    }
    app.data.links.push((first + 1, first));
    app.data
        .items
        .push(Item::new(5, NOTE, 0., 0., String::new()));
    app.data.items.push(Item::new(6, 2, 0., 0., String::new()));
    app.data.links.extend([(5, 6), (first, 6)]);
    assert_eq!(
        app.data.connected(3),
        vec![1, 4, first, first + 1, first + 2]
    );
    let request = app.stage(3).unwrap();
    let file = request
        .split_whitespace()
        .find(|v| v.ends_with("context.json"))
        .unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(path.join(file)).unwrap()).unwrap();
    let nodes = manifest["items"].as_array().unwrap();
    assert_eq!(nodes.len(), 5);
    assert_eq!(
        nodes
            .iter()
            .filter(|v| v["text"] == "Match navbar on every screen")
            .count(),
        1
    );
    for n in nodes.iter().filter(|v| v["type"] == "Image") {
        assert!(path
            .join(file)
            .parent()
            .unwrap()
            .join(n["file"].as_str().unwrap())
            .is_file());
    }
    assert_eq!(nodes.iter().filter(|v| v["type"] == "Image").count(), 3);
    app.data.library.others.push(library::Page::default());
    app.data.switch(0);
    assert!(app.data.items.is_empty());
    app.data.switch(0);
    assert_eq!(app.data.connected(3).len(), 5);
    for id in ids {
        let file = app.find(id).asset();
        assert!(file.starts_with(Path::new(ROOT).join("data/images")));
        fs::remove_file(file).unwrap();
    }
}
