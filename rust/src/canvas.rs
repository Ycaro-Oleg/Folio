//! The board: camera, cards and shapes, links, ink, selection, handles and pointer gestures.
//!
//! Frame order: history bookkeeping and shortcuts, camera (glide, wheel zoom, panning),
//! the active gesture follows the pointer, then everything is painted and the widgets that
//! can start new gestures are registered bottom to top: paper, items, handles, the tool
//! surface, the style panel and finally the chrome.
use super::*;
use selection::{Gesture, PICK, SNAP};
use tools::*;

const NOTE_PAPER: Color32 = Color32::from_rgb(255, 226, 139);
/// Accent for alignment guides; warm vermilion stays distinct from the green selection.
const GUIDE: Color32 = Color32::from_rgb(222, 86, 58);

/// Paint a sketch's strokes into `r` (its drawing area) at zoom `z`.
pub(crate) fn sketch(p: &Painter, item: &Item, r: Rect, z: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    ink::paint(&p, item, r.min, z, &[]);
}
pub(crate) fn connect(p: &Painter, a: Rect, b: Rect) {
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
/// Smallest size an item can be resized to (board units).
fn min_size(o: &Item) -> Vec2 {
    match o.kind {
        k if k < SKETCH => vec2(380., 204.),
        RECT | ELLIPSE => vec2(12., 12.),
        DRAWING => vec2(2. * PAD + 4., 2. * PAD + 4.),
        _ => vec2(214., 150.),
    }
}
/// Text field for a text label or a shape label being edited.
fn edit_field(ui: &mut Ui, o: &mut Item, area: Rect, z: f32, focus: bool) -> Response {
    let font = FontId::proportional((shapes::text_size(o) * z).max(1.));
    let color = shapes::label_color(o);
    let id = Id::new(("edit", o.id));
    let res = if o.kind == TEXT {
        let f = font.clone();
        let mut lay = move |ui: &Ui, s: &str, _w: f32| ui.fonts(|t| t.layout_no_wrap(s.to_owned(), f.clone(), color));
        ui.put(
            Rect::from_min_size(area.min, vec2(area.width() + 240. * z, area.height())),
            TextEdit::multiline(&mut o.body)
                .id(id)
                .font(font)
                .text_color(color)
                .frame(false)
                .margin(Margin::symmetric((6. * z).round() as i8, (4. * z).round() as i8))
                .layouter(&mut lay),
        )
    } else {
        let inner = match o.kind {
            ELLIPSE => area.shrink2(area.size() * 0.15),
            ARROW => {
                let [a, b] = o.ends();
                let mid = area.min + ((a + (b - a) * 0.5) - o.rect().min) * z;
                Rect::from_center_size(mid, vec2(240. * z, 10.))
            }
            _ => area.shrink(10. * z),
        };
        let shown = if o.body.is_empty() { " " } else { &o.body };
        let h = ui
            .fonts(|f| f.layout(shown.to_string(), font.clone(), color, inner.width().max(8.)))
            .size()
            .y;
        let row = Rect::from_center_size(inner.center(), vec2(inner.width().max(8.), h));
        if o.kind == ARROW {
            ui.painter().rect_filled(row.expand2(vec2(6., 3.) * z), (6. * z) as u8, CARD);
        }
        ui.put(
            row,
            TextEdit::multiline(&mut o.body)
                .id(id)
                .font(font)
                .text_color(color)
                .frame(false)
                .margin(Margin::ZERO)
                .desired_rows(1)
                .horizontal_align(Align::Center),
        )
    };
    if focus {
        res.request_focus();
    }
    res
}
impl App {
    pub(crate) fn save_board(&mut self) {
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
    pub(crate) fn find(&self, id: u64) -> &Item {
        self.data.items.iter().find(|v| v.id == id).unwrap()
    }
    fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.data.items.iter_mut().find(|v| v.id == id)
    }
    pub(crate) fn reset(&mut self) {
        self.source = None;
        self.focus = None;
        self.notice.clear();
        self.tool = 0;
        self.ed.gesture = Gesture::Idle;
        self.end_edit();
        self.ed.erasing.clear();
        self.ed.guides.clear();
    }
    /// Finish editing a label: trim it, and drop a text label left empty.
    pub(crate) fn end_edit(&mut self) {
        let Some(id) = self.ed.editing.take() else {
            return;
        };
        if let Some(i) = self.data.items.iter().position(|o| o.id == id) {
            let o = &mut self.data.items[i];
            let trimmed = o.body.trim_end();
            if trimmed.len() != o.body.len() {
                o.body = trimmed.to_string();
            }
            if o.kind == TEXT && o.body.trim().is_empty() {
                self.data.items.remove(i);
                self.data.links.retain(|(a, b)| *a != id && *b != id);
                self.ed.selected.retain(|v| *v != id);
            }
            self.dirty = true;
        }
    }
    pub(crate) fn add(&mut self, k: usize, ctx: &Context) -> Result<(), String> {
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
            let mut term = Terminal::open(k, Path::new(&item.folder), ctx.clone(), false, startup)?;
            if let Some(b) = term.bridge.as_mut() {
                b.enabled = self.dialog == Some(Dialog::Add) && self.setup.canvas;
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
        self.ed.selected = vec![id];
        self.fit(ctx.screen_rect());
        self.dirty = true;
        self.dialog = None;
        if k == SKETCH {
            self.tool = PEN
        }
        Ok(())
    }
    /// Glide the camera so every item fits in the viewport.
    pub(crate) fn fit(&mut self, r: Rect) {
        let b = self
            .data
            .items
            .iter()
            .fold(Rect::NOTHING, |b, i| b.union(i.rect()));
        let goal = if b.is_positive() {
            self.framing(r, b, 1.1)
        } else {
            (Vec2::ZERO, 1.)
        };
        if self.frames == 0 {
            // The first frame opens already framed instead of zooming in.
            (self.pan, self.z) = goal;
            self.ed.goal = None;
        } else {
            self.ed.goal = Some(goal);
        }
    }
    /// Record an undo step when the board settles (see history.rs).
    fn track(&mut self, ctx: &Context, now: f64) {
        let typing = ctx.wants_keyboard_input();
        let (pressed, down, typed) = ctx.input(|i| {
            (
                i.pointer.any_pressed(),
                i.pointer.any_down(),
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Cut)),
            )
        });
        // Typing into a note coalesces into one step per pause; board commands and
        // gestures are recorded as soon as the board is idle again.
        if typed && typing {
            self.ed.last_key = now;
        }
        if self.ed.editing.is_some() {
            // A text label being edited is one step, recorded when editing ends.
            return;
        }
        const PAUSE: f64 = 0.9;
        let quiet = !typing || now - self.ed.last_key >= PAUSE;
        if pressed || (!down && self.ed.idle() && quiet) {
            self.ed.history.commit(&self.data);
        } else if !down && self.ed.idle() && self.ed.history.pending(&self.data) {
            let wait = PAUSE - (now - self.ed.last_key) + 0.02;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.02)));
        }
    }
    /// Move the selection, starting from board position `from`.
    fn begin_move(&mut self, from: Pos2) {
        let start = self
            .data
            .items
            .iter()
            .filter(|o| self.ed.is(o.id))
            .map(|o| (o.id, o.x, o.y))
            .collect();
        self.ed.gesture = Gesture::Move { from, start };
    }
    /// Bring a card above the other cards without covering shapes drawn on top of it.
    fn raise(&mut self, id: u64) {
        let Some(i) = self.data.items.iter().position(|t| t.id == id) else {
            return;
        };
        let v = self.data.items.remove(i);
        let at = self
            .data
            .items
            .iter()
            .rposition(|o| !o.is_shape())
            .map_or(0, |j| j + 1)
            .max(i);
        self.data.items.insert(at, v);
    }
    /// Follow the pointer with the active gesture and finish it when the button is released.
    fn drive(&mut self, ctx: &Context, wp: Pos2, z: f32, now: f64, seen: Rect) {
        let (down, shift, ctrl) = ctx.input(|i| (i.pointer.primary_down(), i.modifiers.shift, i.modifiers.ctrl));
        let mut g = std::mem::take(&mut self.ed.gesture);
        match &mut g {
            Gesture::Idle | Gesture::Pan => {}
            Gesture::Marquee { from, to, base } => {
                *to = wp;
                let mut sel = base.clone();
                for id in selection::brush(&self.data.items, Rect::from_two_pos(*from, *to)) {
                    if !sel.contains(&id) {
                        sel.push(id);
                    }
                }
                self.ed.selected = sel;
            }
            Gesture::Move { from, start } => {
                let mut d = wp - *from;
                if shift {
                    if d.x.abs() > d.y.abs() {
                        d.y = 0.
                    } else {
                        d.x = 0.
                    }
                }
                let size: HashMap<u64, Vec2> = self.data.items.iter().map(|o| (o.id, vec2(o.w, o.h))).collect();
                let b0 = start.iter().fold(Rect::NOTHING, |b, (id, x, y)| {
                    b.union(Rect::from_min_size(pos2(*x, *y), size.get(id).copied().unwrap_or_default()))
                });
                self.ed.guides.clear();
                if self.ed.grid {
                    d = vec2(
                        selection::to_grid(b0.min.x + d.x) - b0.min.x,
                        selection::to_grid(b0.min.y + d.y) - b0.min.y,
                    );
                } else if !ctrl && b0.is_positive() {
                    let others: Vec<Rect> = self
                        .data
                        .items
                        .iter()
                        .filter(|o| !start.iter().any(|s| s.0 == o.id) && o.rect().intersects(seen))
                        .map(|o| o.rect())
                        .collect();
                    let (adj, guides) = selection::snap(b0.translate(d), &others, SNAP / z);
                    d += adj;
                    self.ed.guides = guides;
                }
                for (id, x, y) in start.iter() {
                    if let Some(o) = self.data.items.iter_mut().find(|o| o.id == *id) {
                        if o.x != x + d.x || o.y != y + d.y {
                            o.x = x + d.x;
                            o.y = y + d.y;
                            self.dirty = true;
                        }
                    }
                }
            }
            Gesture::Resize { id, handle, from, orig } => {
                let keep = shift || (orig.kind == IMAGE && *handle < 4);
                let mut r = shapes::drag_handle(orig.rect(), *handle, wp - *from, min_size(orig), keep);
                if orig.kind == SKETCH {
                    // Strokes stay where they are; the sheet cannot crop them.
                    let mut ink = Rect::NOTHING;
                    for pt in orig.lines.iter().flatten() {
                        ink.extend_with(Pos2::from(*pt) + vec2(orig.x, orig.y + 38.));
                    }
                    if ink.min.x <= ink.max.x {
                        let ink = ink.expand(4.);
                        r.min.x = r.min.x.min(ink.min.x);
                        r.min.y = r.min.y.min(ink.min.y - 38.);
                        r.max.x = r.max.x.max(ink.max.x);
                        r.max.y = r.max.y.max(ink.max.y);
                    }
                }
                self.ed.guides.clear();
                if self.ed.grid {
                    let g = selection::to_grid;
                    let h = *handle;
                    if matches!(h, 0 | 3 | 7) {
                        r.min.x = g(r.min.x)
                    }
                    if matches!(h, 1 | 2 | 5) {
                        r.max.x = g(r.max.x)
                    }
                    if matches!(h, 0 | 1 | 4) {
                        r.min.y = g(r.min.y)
                    }
                    if matches!(h, 2 | 3 | 6) {
                        r.max.y = g(r.max.y)
                    }
                }
                let o = orig.clone();
                if let Some(item) = self.data.items.iter_mut().find(|v| v.id == *id) {
                    item.x = r.min.x;
                    item.y = r.min.y;
                    item.w = r.width();
                    item.h = r.height();
                    match o.kind {
                        DRAWING => item.scale_from(&o),
                        SKETCH => {
                            let dx = o.x - item.x;
                            let dy = o.y - item.y;
                            item.lines = o
                                .lines
                                .iter()
                                .map(|l| l.iter().map(|p| [p[0] + dx, p[1] + dy]).collect())
                                .collect();
                        }
                        _ => {}
                    }
                    self.dirty = true;
                }
            }
            Gesture::Endpoint { id, end } => {
                let grid = self.ed.grid;
                if let Some(o) = self.data.items.iter_mut().find(|v| v.id == *id) {
                    let [a, b] = o.ends();
                    let other = if *end == 0 { b } else { a };
                    let mut p = wp;
                    if grid {
                        p = pos2(selection::to_grid(p.x), selection::to_grid(p.y));
                    }
                    if shift {
                        p = angle_snap(other, p);
                    }
                    if *end == 0 {
                        o.set_ends(p, b)
                    } else {
                        o.set_ends(a, p)
                    }
                    self.dirty = true;
                }
            }
            Gesture::Draw { sheet, pts, .. } => {
                let local = match sheet {
                    Some(id) => match self.data.items.iter().find(|v| v.id == *id) {
                        Some(o) => {
                            let body = rr(o.x, o.y + 38., o.w, o.h - 38.);
                            (body.clamp(wp) - body.min).to_pos2()
                        }
                        None => {
                            self.ed.gesture = Gesture::Idle;
                            return;
                        }
                    },
                    None => wp,
                };
                ink::feed(pts, local, 0.7 / z);
                ctx.request_repaint();
            }
            Gesture::Erase { last } => {
                self.erase_along(*last, wp, z);
                *last = wp;
            }
            Gesture::Create { kind, from, to } => {
                let mut p = wp;
                if self.ed.grid {
                    p = pos2(selection::to_grid(p.x), selection::to_grid(p.y));
                }
                if shift {
                    p = if *kind == ARROW {
                        angle_snap(*from, p)
                    } else {
                        let d = p - *from;
                        let s = d.x.abs().max(d.y.abs());
                        *from + vec2(s * d.x.signum(), s * d.y.signum())
                    };
                }
                *to = p;
            }
        }
        if down {
            self.ed.gesture = g;
            return;
        }
        if !matches!(g, Gesture::Idle) {
            self.ed.guides.clear();
        }
        match g {
            Gesture::Draw { sheet, pts, pen } => self.commit_stroke(sheet, pts, pen, wp, now),
            Gesture::Erase { .. } => self.apply_erase(),
            Gesture::Create { kind, from, to } => self.create_shape(kind, from, to, z),
            _ => {}
        }
    }
    fn commit_stroke(&mut self, sheet: Option<u64>, mut pts: Vec<[f32; 2]>, pen: Pen, wp: Pos2, now: f64) {
        if pts.is_empty() {
            return;
        }
        if let Some(id) = sheet {
            if let Some(o) = self.item_mut(id) {
                let body = rr(o.x, o.y + 38., o.w, o.h - 38.);
                ink::finish(&mut pts, (body.clamp(wp) - body.min).to_pos2());
                o.push_stroke(pts, pen);
                self.focus = Some(id);
                self.dirty = true;
            }
            return;
        }
        ink::finish(&mut pts, wp);
        let b = pts.iter().fold(Rect::NOTHING, |b, p| b.union(Rect::from_min_size(Pos2::from(*p), Vec2::ZERO)));
        // Strokes drawn in quick succession nearby join one drawing (handwriting, hatching).
        let merge = self
            .ed
            .last_ink
            .filter(|(_, t)| now - t < 1.6)
            .and_then(|(id, _)| {
                self.data
                    .items
                    .iter()
                    .position(|o| o.id == id && o.kind == DRAWING && o.rect().expand(56.).intersects(b))
            });
        let id = if let Some(i) = merge {
            let o = &mut self.data.items[i];
            let off = vec2(o.x, o.y);
            o.push_stroke(pts.iter().map(|p| [p[0] - off.x, p[1] - off.y]).collect(), pen);
            o.wrap();
            o.id
        } else {
            let mut o = Item::new(self.data.next, DRAWING, 0., 0., self.data.folder.clone());
            o.push_stroke(pts, pen);
            o.wrap();
            self.data.next += 1;
            let id = o.id;
            self.data.items.push(o);
            id
        };
        self.ed.last_ink = Some((id, now));
        self.dirty = true;
    }
    fn erase_along(&mut self, a: Pos2, b: Pos2, z: f32) {
        let reach = 7. / z;
        let path = Rect::from_two_pos(a, b).expand(reach);
        let mut found = vec![];
        for o in &self.data.items {
            if !o.rect().expand(30.).intersects(path) {
                continue;
            }
            match o.kind {
                SKETCH | DRAWING => {
                    let off = vec2(o.x, o.y) + o.ink_origin();
                    for (i, l) in o.lines.iter().enumerate() {
                        if ink::touches(l, a - off, b - off, reach + ink::radius(o.stroke_pen(i))) {
                            found.push((o.id, i));
                        }
                    }
                }
                k if k >= RECT => {
                    let steps = ((b - a).length() / (reach * 0.8)).ceil().clamp(1., 64.) as usize;
                    if (0..=steps).any(|s| {
                        let q = a + (b - a) * (s as f32 / steps as f32);
                        selection::hit(std::slice::from_ref(o), q, reach).is_some_and(|h| !h.soft)
                    }) {
                        found.push((o.id, usize::MAX));
                    }
                }
                _ => {}
            }
        }
        for f in found {
            if !self.ed.erasing.contains(&f) {
                self.ed.erasing.push(f);
            }
        }
    }
    fn apply_erase(&mut self) {
        let marks = std::mem::take(&mut self.ed.erasing);
        if marks.is_empty() {
            return;
        }
        let mut gone: Vec<u64> = marks.iter().filter(|m| m.1 == usize::MAX).map(|m| m.0).collect();
        for o in &mut self.data.items {
            let mut idx: Vec<usize> = marks.iter().filter(|m| m.0 == o.id && m.1 != usize::MAX).map(|m| m.1).collect();
            if idx.is_empty() {
                continue;
            }
            idx.sort_unstable_by(|a, b| b.cmp(a));
            for i in idx {
                o.remove_stroke(i);
            }
            if o.kind == DRAWING {
                if o.lines.is_empty() {
                    gone.push(o.id);
                } else {
                    o.wrap();
                }
            }
        }
        self.data.items.retain(|o| !gone.contains(&o.id));
        self.data.links.retain(|(a, b)| !gone.contains(a) && !gone.contains(b));
        self.ed.selected.retain(|id| !gone.contains(id));
        self.dirty = true;
    }
    fn create_shape(&mut self, kind: usize, from: Pos2, to: Pos2, z: f32) {
        let mut o = Item::new(self.data.next, kind, 0., 0., self.data.folder.clone());
        o.pen = self.ed.shape_pen;
        if kind == ARROW {
            o.fill = self.ed.arrow;
            let to = if from.distance(to) * z < 8. { from + vec2(160., 0.) } else { to };
            o.set_ends(from, to);
        } else {
            o.fill = self.ed.fill;
            let r = Rect::from_two_pos(from, to);
            let r = if r.width() * z < 8. && r.height() * z < 8. {
                Rect::from_center_size(from, vec2(o.w, o.h))
            } else {
                r
            };
            o.x = r.min.x;
            o.y = r.min.y;
            o.w = r.width().max(12.);
            o.h = r.height().max(12.);
        }
        self.data.next += 1;
        self.ed.selected = vec![o.id];
        self.data.items.push(o);
        self.tool = SELECT;
        self.dirty = true;
    }
    fn create_text(&mut self, ctx: &Context, at: Pos2) {
        let mut o = Item::new(self.data.next, TEXT, at.x, at.y, self.data.folder.clone());
        o.pen = self.ed.text_pen;
        let s = shapes::text_box(ctx, &o);
        o.w = s.x;
        o.h = s.y;
        o.x -= 6.;
        o.y -= o.h / 2.;
        self.data.next += 1;
        self.ed.selected = vec![o.id];
        self.ed.editing = Some(o.id);
        self.ed.focus_edit = true;
        self.data.items.push(o);
        self.tool = SELECT;
        self.focus = None;
        self.dirty = true;
    }
    pub(crate) fn board(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let p = ui.painter().clone();
        let view = self.viewport(r);
        let center = view.center() - vec2(0., 14.);
        let work = rr(view.left(), 58., view.width(), r.height() - 58.);
        let pointer = ctx.pointer_hover_pos().unwrap_or_default();
        let dock = self.dock_rect(r);
        let now = ctx.input(|i| i.time);
        let shift = ctx.input(|i| i.modifiers.shift);
        let press = ctx.input(|i| i.pointer.press_origin()).unwrap_or(pointer);
        let aa = 1. / ctx.pixels_per_point();
        let keys = self.board_keys(ctx);
        self.track(ctx, now);
        if keys {
            self.shortcuts(ctx, r);
        }
        let space = keys && ctx.input(|i| i.key_down(Key::Space));
        let tool = if space || matches!(self.ed.gesture, Gesture::Pan) {
            HAND
        } else {
            self.tool
        };

        // Camera: glide, wheel zoom around the cursor, middle button and hand panning.
        if self.ed.step(&mut self.pan, &mut self.z, now) {
            ctx.request_repaint();
        }
        let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
        let old_origin = center + self.pan;
        let in_terminal = selection::hit(&self.data.items, ((pointer - old_origin) / self.z).to_pos2(), 0.)
            .is_some_and(|h| self.terms.contains_key(&h.id));
        if self.dialog.is_none() && work.contains(pointer) && (!in_terminal || ctx.input(|i| i.modifiers.ctrl)) {
            let z = (self.z * (scroll * 0.002).exp() * ctx.input(|i| i.zoom_delta())).clamp(0.28, 2.0);
            if z != self.z {
                self.pan += (pointer - old_origin) * (1. - z / self.z);
                self.z = z;
                self.ed.glide = None;
            }
        }
        let (mid_press, mid_down, delta) = ctx.input(|i| {
            (
                i.pointer.button_pressed(PointerButton::Middle),
                i.pointer.middle_down(),
                i.pointer.delta(),
            )
        });
        if mid_press && work.contains(pointer) && self.dialog.is_none() {
            self.ed.middle = true;
        }
        if !mid_down {
            self.ed.middle = false;
        }
        if self.ed.middle || matches!(self.ed.gesture, Gesture::Pan) {
            self.pan += delta;
            self.ed.glide = None;
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        let origin = center + self.pan;
        let z = self.z;
        let world = |s: Pos2| ((s - origin) / z).to_pos2();
        let screen = |w: Pos2| origin + w.to_vec2() * z;
        let seen = Rect::from_min_max(world(work.min), world(work.max));
        let wp = world(ctx.input(|i| i.pointer.interact_pos()).unwrap_or(pointer));
        self.drive(ctx, wp, z, now, seen);

        p.image(
            self.texture.id(),
            r,
            Rect::from_min_size(Pos2::ZERO, r.size() / 384.),
            Color32::WHITE,
        );
        let gap = 23. * z.max(0.65);
        let dot = Color32::from_black_alpha(if self.ed.grid { 62 } else { 39 });
        for i in 0..=(r.width() / gap) as i32 {
            for j in 0..=(r.height() / gap) as i32 {
                p.circle_filled(
                    pos2(
                        origin.x.rem_euclid(gap) + i as f32 * gap,
                        origin.y.rem_euclid(gap) + j as f32 * gap,
                    ),
                    if self.ed.grid { 1. } else { 0.8 },
                    dot,
                );
            }
        }
        let rects: HashMap<_, _> = self
            .data
            .items
            .iter()
            .map(|o| (o.id, Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z)))
            .collect();
        for &(a, b) in &self.data.links {
            if let (Some(a), Some(b)) = (rects.get(&a), rects.get(&b)) {
                connect(&p, *a, *b);
            }
        }
        if let Some(src) = self.source.and_then(|id| rects.get(&id)) {
            p.line_segment([src.center(), pointer], (1.7, GREEN));
        }

        // What the pointer is over. A shape drawn on top of a card takes the pointer there.
        let live = work.contains(pointer) && !dock.contains(pointer);
        let pick = live
            .then(|| selection::hit(&self.data.items, world(pointer), PICK / z))
            .flatten();
        let over = pick
            .filter(|h| !h.soft)
            .and_then(|h| self.data.items.iter().position(|o| o.id == h.id && o.is_shape()));
        let takeover = takes_surface(tool) && self.dialog.is_none();

        // Paper: deselect, marquee, and the shapes without widgets of their own.
        let bg = ui.interact(work, Id::new("paper"), Sense::click_and_drag());
        if !takeover && tool == SELECT {
            if bg.drag_started_by(PointerButton::Primary) {
                let from = world(press);
                match selection::hit(&self.data.items, from, PICK / z) {
                    Some(h) if !h.soft || self.ed.is(h.id) => {
                        if !self.ed.is(h.id) {
                            self.ed.select(h.id, shift);
                        }
                        self.begin_move(from);
                    }
                    _ => {
                        self.ed.gesture = Gesture::Marquee {
                            from,
                            to: from,
                            base: if shift { self.ed.selected.clone() } else { vec![] },
                        };
                    }
                }
                self.focus = None;
                self.ed.editing = None;
            }
            if bg.clicked() {
                match selection::hit(&self.data.items, world(pointer), PICK / z) {
                    Some(h) if shift => self.ed.toggle(h.id),
                    Some(h) => self.ed.select(h.id, false),
                    None if shift => {}
                    None => self.ed.selected.clear(),
                }
                self.focus = None;
                self.source = None;
            }
            if bg.double_clicked() {
                match selection::hit(&self.data.items, world(pointer), PICK / z) {
                    Some(h) => {
                        if self.data.items.iter().any(|o| o.id == h.id && o.is_shape() && o.kind != DRAWING) {
                            self.ed.selected = vec![h.id];
                            self.ed.editing = Some(h.id);
                            self.ed.focus_edit = true;
                        }
                    }
                    None => self.create_text(ctx, world(pointer)),
                }
            }
        } else if bg.clicked() {
            self.focus = None;
            self.source = None;
        }

        let mut link = None;
        let mut resume = None;
        let mut raise = None;
        let mut undo = None;
        let mut grab = None;
        let mut chosen = None;
        let mut draw = None;
        let mut done_edit = None;
        let editing = self.ed.editing;
        let focus_edit = editing.is_some() && std::mem::take(&mut self.ed.focus_edit);
        let erasing = self.ed.erasing.clone();
        let cp = p.with_clip_rect(work);
        for (index, o) in self.data.items.iter_mut().enumerate() {
            let id = o.id;
            let area = rects[&id];
            if !work.intersects(area) && editing != Some(id) {
                continue;
            }
            if o.is_shape() {
                if o.kind == TEXT {
                    let s = shapes::text_box(ctx, o);
                    if (o.w - s.x).abs() > 0.5 || (o.h - s.y).abs() > 0.5 {
                        o.w = s.x;
                        o.h = s.y;
                    }
                }
                let area = Rect::from_min_size(area.min, vec2(o.w, o.h) * z);
                if o.kind == DRAWING {
                    let idx: Vec<usize> = erasing.iter().filter(|e| e.0 == id).map(|e| e.1).collect();
                    ink::paint(&cp, o, area.min, z, &idx);
                } else {
                    let fade = erasing.contains(&(id, usize::MAX));
                    shapes::paint(&cp, o, area, z, fade, editing == Some(id));
                }
                if editing == Some(id) {
                    let res = edit_field(ui, o, area, z, focus_edit);
                    if res.lost_focus() || (!focus_edit && !res.has_focus() && !res.gained_focus()) {
                        done_edit = Some(id);
                    }
                }
                if tool == LINK {
                    let choice = ui
                        .interact(area.intersect(work), Id::new(("link", id)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if choice.hovered() {
                        cp.rect_stroke(area.expand(4.), 6, (2., GREEN), StrokeKind::Outside);
                    }
                    if choice.clicked() {
                        link = Some(id)
                    }
                }
                continue;
            }
            let head = Rect::from_min_size(area.min, vec2(area.width(), 38. * z));
            let body = Rect::from_min_max(head.left_bottom(), area.max);
            let term = o.kind < SKETCH;
            let note = o.kind == NOTE;
            let focus = self.focus == Some(id);
            // The pointer is over a shape drawn above this card: leave the pointer to it.
            let shadowed = over.is_some_and(|s| s > index) && area.contains(pointer);
            surface(
                &cp,
                area,
                (14. * z) as u8,
                if note { NOTE_PAPER } else { CARD },
                if self.source == Some(id) || (focus && term) {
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
            let active = pick.is_some_and(|h| h.id == id) && live;
            if tool != LINK && !shadowed {
                let top = ui
                    .interact(
                        Rect::from_min_max(head.min, head.max - vec2(74. * z, 0.)),
                        Id::new(("drag", id)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Grab);
                if top.drag_started_by(PointerButton::Primary) {
                    grab = Some(id);
                }
                if top.clicked() {
                    chosen = Some(id);
                }
            }
            icon(&cp, head.left_center() + vec2(21. * z, 0.), model::glyph(o.kind), 17. * z, INK);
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
                if live && tool != LINK {
                    if let Some(bridge) = self.terms.get_mut(&id).and_then(|t| t.bridge.as_mut()) {
                        let toggle = Rect::from_center_size(
                            head.right_center() - vec2(53. * z, 0.),
                            vec2(32. * z, 29. * z),
                        );
                        if btn(
                            ui,
                            toggle,
                            "panels-top-left",
                            "",
                            if bridge.enabled {
                                "Pause canvas access"
                            } else {
                                "Allow this agent to read and edit this board"
                            },
                            bridge.enabled,
                        ) {
                            bridge.enabled = !bridge.enabled;
                            self.notice = if bridge.enabled {
                                "Canvas access on · ask the agent to use Folio canvas"
                            } else {
                                "Canvas access paused"
                            }
                            .into();
                        }
                    }
                }
                let tint = workspace::TINT[o.tint.min(4)];
                cp.line_segment(
                    [
                        head.left_bottom() + vec2(4., -1.),
                        head.right_bottom() - vec2(4., 1.),
                    ],
                    (2., tint),
                );
                if live && o.monitor && self.terms[&id].active() {
                    cp.circle_filled(head.right_center() - vec2(79. * z, 0.), 4., tint);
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
                let idx: Vec<usize> = erasing.iter().filter(|e| e.0 == id).map(|e| e.1).collect();
                ink::paint(&cp.with_clip_rect(body.intersect(work)), o, body.min, z, &idx);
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
            if tool == LINK || shadowed {
                if tool == LINK {
                    let choice = ui
                        .interact(area.intersect(work), Id::new(("link", id)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if choice.hovered() {
                        cp.rect_stroke(area, 12, (2., GREEN), StrokeKind::Inside);
                    }
                    if choice.clicked() {
                        link = Some(id)
                    }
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
                let photo = ui
                    .interact(body.intersect(work), Id::new(("photo", id)), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::Grab);
                if photo.drag_started_by(PointerButton::Primary) {
                    grab = Some(id);
                }
                if photo.clicked() {
                    chosen = Some(id);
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
                if edit.gained_focus() {
                    self.ed.selected = vec![id];
                }
                if edit.has_focus() {
                    self.focus = None;
                }
            } else if term {
                let screen = body;
                let content = ui
                    .interact(
                        screen.intersect(work),
                        Id::new(("term", id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::Text);
                if content.clicked() {
                    chosen = Some(id);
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
                let sheet = ui
                    .interact(body.intersect(work), Id::new(("draw", id)), Sense::drag())
                    .on_hover_cursor(CursorIcon::Crosshair);
                if sheet.drag_started_by(PointerButton::Primary) && tool == SELECT {
                    draw = Some(id);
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
        if done_edit.is_some() {
            self.end_edit();
        }
        if let Some(id) = chosen {
            if shift {
                self.ed.toggle(id);
            } else {
                self.ed.select(id, false);
            }
            self.focus = Some(id);
            raise = Some(id);
        }
        if let Some(id) = grab {
            if !self.ed.is(id) {
                self.ed.select(id, shift);
            }
            self.focus = Some(id);
            raise = Some(id);
            self.begin_move(world(press));
        }
        if let Some(id) = draw {
            if let Some(o) = self.data.items.iter().find(|v| v.id == id) {
                let body = rr(o.x, o.y + 38., o.w, o.h - 38.);
                let at = (body.clamp(world(press)) - body.min).to_pos2();
                self.ed.gesture = Gesture::Draw {
                    sheet: Some(id),
                    pts: vec![at.into()],
                    pen: self.ed.pen,
                };
                self.focus = Some(id);
            }
        }
        if let Some(id) = raise {
            self.raise(id);
        }
        if let Some(id) = undo {
            if let Some(o) = self.item_mut(id) {
                let n = o.lines.len();
                if n > 0 {
                    o.remove_stroke(n - 1);
                }
            }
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

        // Selection handles sit above every item.
        if tool == SELECT && !takeover && matches!(self.ed.gesture, Gesture::Idle | Gesture::Resize { .. } | Gesture::Endpoint { .. }) {
            if let [id] = self.ed.selected[..] {
                if let Some(o) = self.data.items.iter().find(|o| o.id == id) {
                    let sr = Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z);
                    let mut start = None;
                    if o.kind == ARROW {
                        for (end, at) in o.ends().into_iter().enumerate() {
                            let c = screen(at);
                            let h = ui
                                .interact(Rect::from_center_size(c, vec2(16., 16.)), Id::new(("end", end)), Sense::drag())
                                .on_hover_cursor(CursorIcon::Grab);
                            let hot = ctx.animate_bool_with_time(h.id.with("hot"), h.hovered() || h.dragged(), 0.1);
                            p.circle(c, 5.5 + hot * 1.5, CARD, Stroke::new(1.5_f32, GREEN));
                            if h.drag_started_by(PointerButton::Primary) {
                                start = Some(Gesture::Endpoint { id, end });
                            }
                        }
                    } else if o.kind != TEXT {
                        let frame = sr.expand(if o.is_shape() { 4. } else { 5. });
                        for (k, c) in shapes::handles(frame).into_iter().enumerate() {
                            let h = ui
                                .interact(Rect::from_center_size(c, vec2(14., 14.)), Id::new(("handle", k)), Sense::drag())
                                .on_hover_cursor(shapes::handle_cursor(k));
                            let hot = ctx.animate_bool_with_time(h.id.with("hot"), h.hovered() || h.dragged(), 0.1);
                            shapes::paint_handle(&p, c, hot);
                            if h.drag_started_by(PointerButton::Primary) {
                                start = Some(Gesture::Resize {
                                    id,
                                    handle: k,
                                    from: world(press),
                                    orig: o.clone(),
                                });
                            }
                        }
                    }
                    if let Some(g) = start {
                        self.ed.gesture = g;
                        self.focus = None;
                    }
                }
            }
        }

        // Tool surface: pen, eraser, hand, shapes and text take the whole board.
        if takeover {
            let sense = if tool == T_TEXT { Sense::click() } else { Sense::drag() };
            let s = ui.interact(work, Id::new("tool-surface"), sense);
            let s = s.on_hover_cursor(match tool {
                HAND if matches!(self.ed.gesture, Gesture::Pan) => CursorIcon::Grabbing,
                HAND => CursorIcon::Grab,
                T_TEXT => CursorIcon::Text,
                ERASER => CursorIcon::None,
                _ => CursorIcon::Crosshair,
            });
            if s.drag_started_by(PointerButton::Primary) {
                let from = world(press);
                self.focus = None;
                self.ed.editing = None;
                match tool {
                    PEN => {
                        let sheet = selection::hit(&self.data.items, from, 0.)
                            .and_then(|h| self.data.items.iter().find(|o| o.id == h.id))
                            .filter(|o| o.kind == SKETCH && from.y > o.y + 38.)
                            .map(|o| (o.id, (from - vec2(o.x, o.y + 38.)).into()));
                        self.ed.gesture = Gesture::Draw {
                            sheet: sheet.map(|s| s.0),
                            pts: vec![sheet.map_or(from.into(), |s| s.1)],
                            pen: self.ed.pen,
                        };
                    }
                    ERASER => {
                        self.ed.erasing.clear();
                        self.erase_along(from, from, z);
                        self.ed.gesture = Gesture::Erase { last: from };
                    }
                    HAND => self.ed.gesture = Gesture::Pan,
                    t => {
                        if let Some(kind) = shape_kind(t) {
                            let from = if self.ed.grid {
                                pos2(selection::to_grid(from.x), selection::to_grid(from.y))
                            } else {
                                from
                            };
                            self.ed.gesture = Gesture::Create { kind, from, to: from };
                        }
                    }
                }
            }
            if tool == T_TEXT && s.clicked() {
                let at = world(pointer);
                match selection::hit(&self.data.items, at, PICK / z)
                    .and_then(|h| self.data.items.iter().find(|o| o.id == h.id && o.kind == TEXT))
                {
                    Some(o) => {
                        self.ed.selected = vec![o.id];
                        self.ed.editing = Some(o.id);
                        self.ed.focus_edit = true;
                        self.tool = SELECT;
                    }
                    None => self.create_text(ctx, at),
                }
            }
        }

        // Feedback: hover, selection, marquee, guides, strokes and shapes in progress.
        let fp = p.with_clip_rect(work);
        let hover = pick
            .filter(|h| tool == SELECT && self.ed.idle() && !self.ed.is(h.id) && !takeover)
            .and_then(|h| self.data.items.iter().find(|o| o.id == h.id))
            .filter(|o| o.is_shape() || o.kind == IMAGE);
        self.ed.hover = hover.map(|o| o.id);
        if let Some(o) = hover {
            let sr = Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z);
            let soft = GREEN.gamma_multiply(0.45);
            if o.kind == ARROW {
                let [a, b] = o.ends();
                fp.line_segment([screen(a), screen(b)], Stroke::new(shapes::outline_width(o.pen) * z + 6., GREEN.gamma_multiply(0.16)));
            } else {
                fp.rect_stroke(sr.expand(4.), 6, Stroke::new(1.5_f32, soft), StrokeKind::Middle);
            }
            if pick.is_some_and(|h| !h.soft) {
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
        }
        let chosen: Vec<&Item> = self.data.items.iter().filter(|o| self.ed.is(o.id)).collect();
        let many = chosen.len() > 1;
        let mut group = Rect::NOTHING;
        for o in &chosen {
            let sr = Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z);
            let frame = sr.expand(if o.is_shape() { 4. } else { 5. });
            group = group.union(frame);
            if o.kind == ARROW && !many {
                let [a, b] = o.ends();
                fp.line_segment([screen(a), screen(b)], Stroke::new(shapes::outline_width(o.pen) * z + 6., GREEN.gamma_multiply(0.18)));
                continue;
            }
            let rad = if o.is_shape() { 4 } else { (16. * z).clamp(4., 30.) as u8 };
            fp.rect_stroke(frame, rad, Stroke::new(if many { 1.2_f32 } else { 1.6 }, GREEN), StrokeKind::Middle);
        }
        if many && group.is_positive() {
            let g = group.expand(5.);
            for side in [
                [g.left_top(), g.right_top()],
                [g.right_top(), g.right_bottom()],
                [g.right_bottom(), g.left_bottom()],
                [g.left_bottom(), g.left_top()],
            ] {
                fp.extend(Shape::dashed_line(&side, Stroke::new(1.0_f32, GREEN.gamma_multiply(0.7)), 5., 4.));
            }
            let tag = format!("{} selected", chosen.len());
            let at = g.left_top() - vec2(0., 13.);
            let width = 12. + 7. * tag.len() as f32;
            fp.rect_filled(Rect::from_min_size(at - vec2(0., 9.), vec2(width, 18.)), 9, GREEN);
            fp.text(at + vec2(width / 2., 0.), Align2::CENTER_CENTER, tag, FontId::proportional(11.5), CARD);
        }
        match &self.ed.gesture {
            Gesture::Marquee { from, to, .. } => {
                let m = Rect::from_two_pos(screen(*from), screen(*to));
                fp.rect(m, 3, GREEN.gamma_multiply(0.07), Stroke::new(1.0_f32, GREEN.gamma_multiply(0.75)), StrokeKind::Middle);
            }
            Gesture::Draw { sheet, pts, pen } => {
                let (at, clip) = match sheet.and_then(|id| self.data.items.iter().find(|o| o.id == id)) {
                    Some(o) => {
                        let body = Rect::from_min_size(screen(pos2(o.x, o.y + 38.)), vec2(o.w, o.h - 38.) * z);
                        (body.min, body.intersect(work))
                    }
                    None => (origin, work),
                };
                let mut live = pts.clone();
                let tip = match sheet.and_then(|id| self.data.items.iter().find(|o| o.id == id)) {
                    Some(o) => {
                        let body = rr(o.x, o.y + 38., o.w, o.h - 38.);
                        (body.clamp(wp) - body.min).to_pos2()
                    }
                    None => wp,
                };
                ink::finish(&mut live, tip);
                let mut m = Mesh::default();
                ink::stroke(&mut m, &live, *pen, at, z, aa, false);
                p.with_clip_rect(clip).add(Shape::mesh(m));
            }
            Gesture::Create { kind, from, to } => {
                let mut o = Item::new(0, *kind, 0., 0., String::new());
                o.pen = self.ed.shape_pen;
                if *kind == ARROW {
                    o.fill = self.ed.arrow;
                    o.set_ends(*from, *to);
                } else {
                    o.fill = self.ed.fill;
                    let b = Rect::from_two_pos(*from, *to);
                    (o.x, o.y, o.w, o.h) = (b.min.x, b.min.y, b.width(), b.height());
                }
                let sr = Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z);
                shapes::paint(&fp, &o, sr, z, false, false);
            }
            _ => {}
        }
        for g in &self.ed.guides {
            let (a, b) = (screen(g[0]), screen(g[1]));
            fp.line_segment([a, b], Stroke::new(1.0_f32, GUIDE));
            for c in [a, b] {
                for d in [vec2(3., 3.), vec2(3., -3.)] {
                    fp.line_segment([c - d, c + d], Stroke::new(1.0_f32, GUIDE));
                }
            }
        }
        if let Gesture::Erase { .. } = self.ed.gesture {
            self.ed.trail.push((pointer, now));
        }
        self.ed.trail.retain(|(_, t)| now - t < 0.22);
        if self.ed.trail.len() > 1 {
            for w in self.ed.trail.windows(2) {
                let fade = 1. - ((now - w[1].1) / 0.22) as f32;
                fp.line_segment([w[0].0, w[1].0], Stroke::new(5. * fade + 1., SOFT.gamma_multiply(0.35 * fade)));
            }
            ctx.request_repaint();
        }
        if tool == ERASER && live && !self.ed.middle {
            fp.circle(pointer, 7., CARD.gamma_multiply(0.6), Stroke::new(1.3_f32, SOFT));
        }
        self.style_panel(ui, r, ctx);
        self.chrome(ui, r, ctx);
    }
}
/// Snap `p` so the segment from `a` points at a multiple of 15 degrees.
fn angle_snap(a: Pos2, p: Pos2) -> Pos2 {
    let d = p - a;
    let step = std::f32::consts::PI / 12.;
    let ang = (d.y.atan2(d.x) / step).round() * step;
    a + vec2(ang.cos(), ang.sin()) * d.length()
}
