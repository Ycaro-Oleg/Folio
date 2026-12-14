//! The board: camera, cards and shapes, links, ink, selection, handles and pointer gestures.
//!
//! Frame order: history bookkeeping and shortcuts, camera (glide, wheel zoom, panning),
//! the active gesture follows the pointer, bound arrows settle on their items, then
//! everything is painted and the widgets that can start new gestures are registered bottom to
//! top: paper, items, handles, the tool surface, the toolbars, the style panel and finally the
//! chrome. Every color comes from the active theme (`t()`), so Night paper renders natively.
use super::*;
use selection::{min_size, Gesture, PICK, SNAP};
use tools::*;

/// Paint a sketch's strokes into `r` (its drawing area) at zoom `z`.
pub(crate) fn sketch(p: &Painter, item: &Item, r: Rect, z: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    ink::paint(&p, item, r.min, z, &[]);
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
                let mid = area.min + (links::path_mid(&o.path()) - o.rect().min) * z;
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
            ui.painter().rect_filled(row.expand2(vec2(6., 3.) * z), (6. * z) as u8, t().surface);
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
/// Outline of an item's box (an ellipse for ellipses), used to highlight arrow targets.
fn outline(p: &Painter, o: &Item, sr: Rect, stroke: Stroke, fill: Color32) {
    if o.kind == ELLIPSE {
        let r = sr.expand(5.);
        p.add(Shape::ellipse_filled(r.center(), r.size() * 0.5, fill));
        p.add(Shape::ellipse_stroke(r.center(), r.size() * 0.5, stroke));
    } else {
        let rad = if o.is_shape() { 8 } else { 18 };
        p.rect(sr.expand(5.), rad, fill, stroke, StrokeKind::Middle);
    }
}
impl App {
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
        self.ed.bind_hint = None;
        self.ed.label = None;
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
                    if o.x >= item.x - 40. && !o.locked {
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
        self.ed.link = None;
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
    /// Move the selection, starting from board position `from`. Locked items stay.
    fn begin_move(&mut self, from: Pos2) {
        let mut start: Vec<(u64, f32, f32)> = self
            .data
            .items
            .iter()
            .filter(|o| self.ed.is(o.id) && !o.locked)
            .map(|o| (o.id, o.x, o.y))
            .collect();
        // Frames carry everything inside them.
        frame::carry(&self.data.items, &mut start);
        if start.is_empty() {
            self.notice = "Locked · Shift+L unlocks".into();
            return;
        }
        let binds = self
            .data
            .items
            .iter()
            .filter(|o| o.kind == ARROW && start.iter().any(|s| s.0 == o.id))
            .map(|o| (o.id, o.binds))
            .collect();
        self.ed.gesture = Gesture::Move { from, start, binds };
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
    /// What an arrow end at `wp` would bind to: the binding and the hint to show.
    fn bind_here(&self, wp: Pos2, skip: u64, precise: bool, z: f32) -> (Option<Bind>, Option<(u64, Option<Pos2>)>) {
        let Some(o) = links::target(&self.data.items, wp, skip, 8. / z)
            .or_else(|| frame::bind_target(&self.data.items, wp, skip, 8. / z))
            .and_then(|id| self.data.items.iter().find(|o| o.id == id)) else {
            return (None, None);
        };
        let b = links::bind_at(o, wp, precise, 14. / z);
        (Some(b), Some((o.id, b.precise.then(|| links::aim(o.rect(), &b)))))
    }
    /// Follow the pointer with the active gesture and finish it when the button is released.
    fn drive(&mut self, ctx: &Context, wp: Pos2, z: f32, now: f64, seen: Rect) {
        let (down, shift, ctrl, alt) = ctx.input(|i| (i.pointer.primary_down(), i.modifiers.shift, i.modifiers.ctrl, i.modifiers.alt));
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
            Gesture::Move { from, start, .. } => {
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
                let moving = |id: u64| start.iter().any(|s| s.0 == id);
                for (id, x, y) in start.iter() {
                    if let Some(o) = self.data.items.iter_mut().find(|o| o.id == *id) {
                        if o.x != x + d.x || o.y != y + d.y {
                            o.x = x + d.x;
                            o.y = y + d.y;
                            // A dragged arrow lets go of the items that stay behind.
                            for b in o.binds.iter_mut() {
                                if b.is_some_and(|b| !moving(b.to)) {
                                    *b = None;
                                }
                            }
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
            Gesture::GroupResize { handle, from, frame, orig } => {
                let mut r = shapes::drag_handle(*frame, *handle, wp - *from, vec2(16., 16.), shift);
                if self.ed.grid {
                    let g = selection::to_grid;
                    r = Rect::from_min_max(pos2(g(r.min.x), g(r.min.y)), pos2(g(r.max.x), g(r.max.y)));
                    if r.width() < 1. || r.height() < 1. {
                        r = *frame;
                    }
                }
                for o0 in orig.iter() {
                    if let Some(o) = self.data.items.iter_mut().find(|v| v.id == o0.id) {
                        selection::scale_into(o, o0, *frame, r);
                    }
                }
                self.dirty = true;
            }
            Gesture::Endpoint { id, end, .. } => {
                let (bind, hint) = self.bind_here(wp, *id, alt, z);
                let grid = self.ed.grid;
                let boxes = links::boxes(&self.data.items);
                if let Some(o) = self.data.items.iter_mut().find(|v| v.id == *id) {
                    let [a, b] = o.ends();
                    let other = if *end == 0 { b } else { a };
                    let mut p = wp;
                    if grid {
                        p = pos2(selection::to_grid(p.x), selection::to_grid(p.y));
                    }
                    if shift && bind.is_none() {
                        p = angle_snap(other, p);
                    }
                    o.binds[*end] = bind;
                    links::tidy(&mut o.binds, *end);
                    if *end == 0 {
                        o.set_ends(p, b)
                    } else {
                        o.set_ends(a, p)
                    }
                    links::reroute(o, &|i| boxes.get(&i).copied());
                    self.dirty = true;
                }
                self.ed.bind_hint = hint;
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
            Gesture::Create { kind, from, to, binds } => {
                let mut p = wp;
                if self.ed.grid {
                    p = pos2(selection::to_grid(p.x), selection::to_grid(p.y));
                }
                if *kind == ARROW {
                    let (bind, hint) = self.bind_here(wp, u64::MAX, alt, z);
                    binds[1] = bind;
                    links::tidy(binds, 1);
                    self.ed.bind_hint = hint;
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
            self.ed.bind_hint = None;
        }
        match g {
            Gesture::Draw { sheet, pts, pen } => self.commit_stroke(sheet, pts, pen, wp, now),
            Gesture::Erase { .. } => self.apply_erase(),
            Gesture::Create { kind, from, to, binds } => self.create_shape(kind, from, to, z, binds),
            Gesture::GroupResize { orig, .. } => {
                // Free curved arrows settle back into a clean curve between their new ends.
                for o0 in orig.iter().filter(|o| o.kind == ARROW && o.route == 1) {
                    if let Some(o) = self.item_mut(o0.id) {
                        links::reroute(o, &|_| None);
                    }
                }
            }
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
                    .position(|o| o.id == id && o.kind == DRAWING && !o.locked && o.rect().expand(56.).intersects(b))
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
            if o.locked || !o.rect().expand(30.).intersects(path) {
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
                // Frames are organization, never erased by a stroke across their border.
                k if k >= RECT && k != FRAME => {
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
    fn create_shape(&mut self, kind: usize, from: Pos2, to: Pos2, z: f32, binds: [Option<Bind>; 2]) {
        if kind == FRAME {
            return self.create_frame(from, to, z);
        }
        let mut o = Item::new(self.data.next, kind, 0., 0., self.data.folder.clone());
        o.pen = self.ed.shape_pen;
        if kind == ARROW {
            o.fill = self.ed.arrow;
            o.route = self.ed.route;
            let short = from.distance(to) * z < 8.;
            let to = if short { from + vec2(160., 0.) } else { to };
            o.set_ends(from, to);
            // A click (no drag) on an item starts a free arrow from it.
            o.binds = if short { [binds[0], None] } else { binds };
            let boxes = links::boxes(&self.data.items);
            links::reroute(&mut o, &|i| boxes.get(&i).copied());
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
        self.ed.link = None;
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
        self.ed.link = None;
        self.ed.editing = Some(o.id);
        self.ed.focus_edit = true;
        self.data.items.push(o);
        self.tool = SELECT;
        self.focus = None;
        self.dirty = true;
    }
    pub(crate) fn board(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let th = t();
        let p = ui.painter().clone();
        let view = self.viewport(r);
        let center = view.center() - vec2(0., 14.);
        let work = rr(view.left(), 58., view.width(), r.height() - 58.);
        let pointer = ctx.pointer_hover_pos().unwrap_or_default();
        let dock = self.dock_rect(r);
        let now = ctx.input(|i| i.time);
        let shift = ctx.input(|i| i.modifiers.shift);
        let alt = ctx.input(|i| i.modifiers.alt);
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
        if self.ed.step(&mut self.pan, &mut self.z, now, motion::reduced_motion(ctx)) {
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
        // Bound arrows follow their items (moved here, by an agent, or by undo), and
        // labels of removed links go with them.
        if links::settle(&mut self.data.items) | links::prune_labels(&mut self.data.items, &self.data.links) {
            self.dirty = true;
        }
        if self.ed.link.is_some_and(|l| !self.data.links.contains(&l)) {
            self.ed.link = None;
        }

        p.image(
            self.texture.id(),
            r,
            Rect::from_min_size(Pos2::ZERO, r.size() / 384.),
            Color32::WHITE,
        );
        let gap = 23. * z.max(0.65);
        let dot = if self.ed.grid { th.dot.gamma_multiply(1.5) } else { th.dot };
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

        // What the pointer is over. A shape drawn on top of a card takes the pointer there.
        let live = work.contains(pointer) && !dock.contains(pointer);
        // Empty space inside a frame is paper for hover and clicks (frame.rs).
        let pick = live.then(|| self.pick_solid(world(pointer), PICK / z)).flatten();
        let over = pick
            .filter(|h| !h.soft)
            .and_then(|h| self.data.items.iter().position(|o| o.id == h.id && o.is_shape()));
        let takeover = takes_surface(tool) && self.dialog.is_none();

        // Frames, behind the links and every item.
        self.paint_frames(&p.with_clip_rect(work), origin, work, pick.map(|h| h.id));

        // Links, under the items. Labels sit on top of the items further down.
        let pills: Vec<(Rect, (u64, u64), String, [Pos2; 4])> = self
            .data
            .links
            .iter()
            .filter_map(|&l| {
                let (ra, rb) = (rects.get(&l.0)?, rects.get(&l.1)?);
                let c = links::link_ctrl(*ra, *rb);
                let s = links::label_of(&self.data.items, l)?;
                let size = links::label_size(z);
                let g = ctx.fonts(|f| f.layout_no_wrap(s.to_string(), FontId::proportional(size), th.ink));
                let pill = Rect::from_center_size(links::bezier(&c, 0.5), g.size() + vec2(size * 1.3, size * 0.55));
                Some((pill, l, s.to_string(), c))
            })
            .collect();
        let pointing = tool == SELECT && !takeover && self.ed.idle() && live && self.dialog.is_none();
        let link_hover = if pointing {
            pills
                .iter()
                .rev()
                .find(|(pill, ..)| pill.contains(pointer))
                .map(|(_, l, ..)| *l)
                .or_else(|| pick.is_none().then(|| links::link_hit(&self.data.links, &rects, pointer, links::LINK_PICK)).flatten())
        } else {
            None
        };
        self.ed.hover_link = link_hover;
        for &(a, b) in &self.data.links {
            if let (Some(ra), Some(rb)) = (rects.get(&a), rects.get(&b)) {
                let c = links::link_ctrl(*ra, *rb);
                if !work.intersects(Rect::from_points(&c).expand(12.)) {
                    continue;
                }
                let hot = motion::fade(ctx, Id::new(("link-hot", a, b)), link_hover == Some((a, b)), 0.12);
                links::paint_link(&p, &c, hot, self.ed.link == Some((a, b)));
            }
        }
        if link_hover.is_some() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        if let Some(src) = self.source.and_then(|id| rects.get(&id)) {
            p.line_segment([src.center(), pointer], (1.7, th.accent));
        }

        // Paper: deselect, marquee, links, and the shapes without widgets of their own.
        let bg = ui.interact(work, Id::new("paper"), Sense::click_and_drag());
        if !takeover && tool == SELECT {
            if bg.drag_started_by(PointerButton::Primary) {
                let from = world(press);
                match self.pick_at(from, PICK / z) {
                    Some(h) if !h.soft || self.ed.is(h.id) => {
                        if !self.ed.is(h.id) {
                            self.ed.select(h.id, shift);
                        }
                        self.ed.link = None;
                        self.begin_move(from);
                    }
                    _ => {
                        self.ed.gesture = Gesture::Marquee {
                            from,
                            to: from,
                            base: if shift { self.ed.selected.clone() } else { vec![] },
                        };
                        self.ed.link = None;
                    }
                }
                self.focus = None;
                self.end_edit();
            }
            if bg.clicked() {
                match (self.pick_solid(world(pointer), PICK / z), link_hover) {
                    (_, Some(l)) if pills.iter().any(|(pill, k, ..)| *k == l && pill.contains(pointer)) => self.choose_link_line(l),
                    (Some(h), _) if shift => self.ed.toggle(h.id),
                    (Some(h), _) => self.ed.select(h.id, false),
                    (None, Some(l)) => self.choose_link_line(l),
                    (None, None) if shift => {}
                    (None, None) => self.ed.selected.clear(),
                }
                if link_hover.is_none() {
                    self.ed.link = None;
                }
                self.focus = None;
                self.source = None;
            }
            if bg.double_clicked() {
                match (self.pick_solid(world(pointer), PICK / z), link_hover) {
                    (_, Some(l)) if pills.iter().any(|(pill, k, ..)| *k == l && pill.contains(pointer)) => {
                        self.choose_link_line(l);
                        self.edit_label();
                    }
                    (Some(h), _) => {
                        if self.data.items.iter().any(|o| o.id == h.id && o.is_shape() && o.kind != DRAWING) {
                            self.ed.selected = vec![h.id];
                            self.ed.editing = Some(h.id);
                            self.ed.focus_edit = true;
                        }
                    }
                    (None, Some(l)) => {
                        self.choose_link_line(l);
                        self.edit_label();
                    }
                    (None, None) => self.create_text(ctx, world(pointer)),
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
        let (frame_link, frame_done) = self.frame_widgets(ui, origin, work, tool, focus_edit);
        link = link.or(frame_link);
        if frame_done {
            done_edit = editing;
        }
        let erasing = self.ed.erasing.clone();
        let cp = p.with_clip_rect(work);
        // A hovered or selected arrow glows underneath itself, so the glow never covers its label.
        let glow_selected = match self.ed.selected[..] {
            [id] => Some(id),
            _ => None,
        };
        let glow_hover = pick
            .filter(|h| tool == SELECT && self.ed.idle() && !takeover && !self.ed.is(h.id))
            .map(|h| h.id);
        for (index, o) in self.data.items.iter_mut().enumerate() {
            let id = o.id;
            let area = rects[&id];
            if o.kind == FRAME {
                continue; // Painted behind everything (frame.rs).
            }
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
                let glow = if glow_selected == Some(id) {
                    Some(0.18)
                } else {
                    (glow_hover == Some(id)).then_some(0.16)
                };
                if let Some(a) = glow.filter(|_| o.kind == ARROW) {
                    let pts: Vec<Pos2> = o.path().into_iter().map(|q| area.min + (q - o.rect().min) * z).collect();
                    cp.add(Shape::line(pts, Stroke::new(shapes::outline_width(o.pen) * z + 6., fade(th.accent, a))));
                }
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
                        cp.rect_stroke(area.expand(4.), 6, (2., th.accent), StrokeKind::Outside);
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
            let fill = match o.kind {
                NOTE => th.note,
                SKETCH => th.sheet,
                _ => th.surface,
            };
            surface(
                &cp,
                area,
                (14. * z) as u8,
                fill,
                if self.source == Some(id) || (focus && term) {
                    th.accent
                } else {
                    th.line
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
                    th.terminal,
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
                    .on_hover_cursor(if o.locked { CursorIcon::Default } else { CursorIcon::Grab });
                if top.drag_started_by(PointerButton::Primary) {
                    grab = Some(id);
                }
                if top.clicked() {
                    chosen = Some(id);
                }
            }
            if term {
                // Provider, role, live status, handoffs and canvas access (agents feature).
                crew::header(ui, &cp, o, head, z, self.terms.get_mut(&id), &mut self.crew, &mut self.notice, tool != LINK, 40. * z);
            } else {
                icon(&cp, head.left_center() + vec2(21. * z, 0.), model::glyph(o.kind), 17. * z, th.ink);
                text(
                    &cp,
                    head.left_center() + vec2(39. * z, 0.),
                    &short(o.name(), 12),
                    15. * z,
                    th.ink,
                    true,
                );
            }
            if o.kind == IMAGE {
                if let Some(img) = self.lib.images.get(&id) {
                    fit_image(&cp, img, body.shrink(5. * z))
                } else {
                    text(&cp, body.center(), "Unavailable", 12., th.muted, false);
                }
            }
            if o.kind == SKETCH {
                cp.line_segment([head.left_bottom(), head.right_bottom()], (1., th.line_soft));
                let idx: Vec<usize> = erasing.iter().filter(|e| e.0 == id).map(|e| e.1).collect();
                ink::paint(&cp.with_clip_rect(body.intersect(work)), o, body.min, z, &idx);
                if o.lines.is_empty() {
                    let at = body.center();
                    icon(&cp, at - vec2(0., 25. * z), "pencil", 22. * z, th.muted);
                    cp.text(
                        at + vec2(0., 10. * z),
                        Align2::CENTER_CENTER,
                        "Draw your prototype here",
                        FontId::proportional(15. * z),
                        th.muted,
                    );
                }
            }
            if tool == LINK || shadowed {
                if tool == LINK {
                    let choice = ui
                        .interact(area.intersect(work), Id::new(("link", id)), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if choice.hovered() {
                        cp.rect_stroke(area, 12, (2., th.accent), StrokeKind::Inside);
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
                        th.ink,
                        body.width() - 24. * z,
                    );
                    cp.galley(body.min + vec2(12., 12.) * z, g, th.ink);
                }
                continue;
            }
            if o.kind == IMAGE {
                let photo = ui
                    .interact(body.intersect(work), Id::new(("photo", id)), Sense::click_and_drag())
                    .on_hover_cursor(if o.locked { CursorIcon::Default } else { CursorIcon::Grab });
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
                        .text_color(th.ink)
                        .hint_text("Write a note…"),
                );
                if edit.changed() {
                    self.dirty = true;
                }
                if edit.gained_focus() {
                    self.ed.selected = vec![id];
                    self.ed.link = None;
                }
                if edit.has_focus() {
                    self.focus = None;
                }
            } else if term {
                // Live session view with selection, scrollback and the restart overlay.
                let wheel = active && !ctx.input(|i| i.modifiers.ctrl);
                let scale = 1. + o.font.min(2) as f32 * 0.15;
                let ev = crew::pane(ui, &cp, o, self.terms.get_mut(&id), &mut self.crew, body, z, scale, focus, wheel);
                if ev.clicked {
                    chosen = Some(id);
                }
                if ev.restart {
                    resume = Some(id)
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
            if o.locked {
                continue;
            }
            let corner = Rect::from_min_size(area.max - vec2(25., 25.), vec2(25., 25.));
            icon(
                &cp,
                corner.center(),
                "move-diagonal-2",
                13.,
                if term { th.line } else { th.muted },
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
            self.ed.link = None;
            self.focus = Some(id);
            raise = Some(id);
        }
        if let Some(id) = grab {
            if !self.ed.is(id) {
                self.ed.select(id, shift);
            }
            self.ed.link = None;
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
            self.restart(id, ctx);
        }

        // Selection handles sit above every item: endpoints for one arrow, eight handles for
        // one box or for the frame of a multi-selection. Locked items have none.
        let frame_of = |o: &Item| Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z).expand(if o.is_shape() { 4. } else { 5. });
        let group = self
            .data
            .items
            .iter()
            .filter(|o| self.ed.is(o.id))
            .fold(Rect::NOTHING, |g, o| g.union(frame_of(o)))
            .expand(5.);
        let handles = tool == SELECT && !takeover && matches!(self.ed.gesture, Gesture::Idle | Gesture::Resize { .. } | Gesture::Endpoint { .. } | Gesture::GroupResize { .. });
        if handles {
            let mut start = None;
            if let [id] = self.ed.selected[..] {
                if let Some(o) = self.data.items.iter().find(|o| o.id == id && !o.locked) {
                    if o.kind == ARROW {
                        for (end, at) in o.ends().into_iter().enumerate() {
                            let c = screen(at);
                            let h = ui
                                .interact(Rect::from_center_size(c, vec2(16., 16.)), Id::new(("end", end)), Sense::drag())
                                .on_hover_cursor(CursorIcon::Grab);
                            let hot = motion::fade(ctx, h.id.with("hot"), h.hovered() || h.dragged(), 0.1);
                            shapes::paint_end(&p, c, hot, o.binds[end].is_some());
                            if h.drag_started_by(PointerButton::Primary) {
                                start = Some(Gesture::Endpoint { id, end, orig: o.clone() });
                            }
                        }
                    } else if o.kind != TEXT {
                        for (k, c) in shapes::handles(frame_of(o)).into_iter().enumerate() {
                            let h = ui
                                .interact(Rect::from_center_size(c, vec2(14., 14.)), Id::new(("handle", k)), Sense::drag())
                                .on_hover_cursor(shapes::handle_cursor(k));
                            let hot = motion::fade(ctx, h.id.with("hot"), h.hovered() || h.dragged(), 0.1);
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
                }
            } else if self.ed.selected.len() > 1 && group.is_positive() {
                let orig: Vec<Item> = self.data.items.iter().filter(|o| self.ed.is(o.id) && !o.locked).cloned().collect();
                if !orig.is_empty() {
                    for (k, c) in shapes::handles(group).into_iter().enumerate() {
                        let h = ui
                            .interact(Rect::from_center_size(c, vec2(14., 14.)), Id::new(("group-handle", k)), Sense::drag())
                            .on_hover_cursor(shapes::handle_cursor(k));
                        let hot = motion::fade(ctx, h.id.with("hot"), h.hovered() || h.dragged(), 0.1);
                        shapes::paint_handle(&p, c, hot);
                        if h.drag_started_by(PointerButton::Primary) {
                            // Board-space frame matching the drawn one, so handles track the pointer.
                            let frame = Rect::from_min_max(world(group.min), world(group.max));
                            start = Some(Gesture::GroupResize { handle: k, from: world(press), frame, orig: orig.clone() });
                        }
                    }
                }
            }
            if let Some(g) = start {
                self.ed.gesture = g;
                self.ed.link = None;
                self.focus = None;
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
                self.end_edit();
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
                        if let Some(kind) = shape_kind(t).or((t == T_FRAME).then_some(FRAME)) {
                            let (b0, _) = if kind == ARROW { self.bind_here(from, u64::MAX, alt, z) } else { (None, None) };
                            let from = if self.ed.grid && b0.is_none() {
                                pos2(selection::to_grid(from.x), selection::to_grid(from.y))
                            } else {
                                from
                            };
                            self.ed.gesture = Gesture::Create { kind, from, to: from, binds: [b0, None] };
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
            // Arrows glow under themselves (item loop above).
            if o.kind != ARROW {
                fp.rect_stroke(sr.expand(4.), 6, Stroke::new(1.5_f32, fade(th.accent, 0.45)), StrokeKind::Middle);
            }
            if pick.is_some_and(|h| !h.soft) && !o.locked {
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
        }
        let chosen: Vec<&Item> = self.data.items.iter().filter(|o| self.ed.is(o.id)).collect();
        let many = chosen.len() > 1;
        for o in &chosen {
            let frame = frame_of(o);
            if o.kind == ARROW && !many {
                continue;
            }
            let rad = if o.is_shape() { 4 } else { (16. * z).clamp(4., 30.) as u8 };
            // In a group the dashed frame leads; each item keeps a quieter outline.
            let stroke = if many { Stroke::new(1.0_f32, fade(th.accent, 0.55)) } else { Stroke::new(1.6_f32, th.accent) };
            fp.rect_stroke(frame, rad, stroke, StrokeKind::Middle);
        }
        if many && group.is_positive() {
            for side in [
                [group.left_top(), group.right_top()],
                [group.right_top(), group.right_bottom()],
                [group.right_bottom(), group.left_bottom()],
                [group.left_bottom(), group.left_top()],
            ] {
                fp.extend(Shape::dashed_line(&side, Stroke::new(1.0_f32, fade(th.accent, 0.7)), 5., 4.));
            }
        }
        // Locked items show a lock at their corner; clicking it unlocks.
        let locked: Vec<(u64, Rect)> = chosen.iter().filter(|o| o.locked).map(|o| (o.id, frame_of(o))).collect();
        if let Some(hint) = self.ed.bind_hint.and_then(|(id, at)| self.data.items.iter().find(|o| o.id == id).map(|o| (o, at))) {
            // The item an arrow end will attach to; precise ends show their exact spot.
            let (o, at) = hint;
            let sr = Rect::from_min_size(screen(pos2(o.x, o.y)), vec2(o.w, o.h) * z);
            outline(&fp, o, sr, Stroke::new(2.0_f32, th.accent), fade(th.accent, 0.06));
            if let Some(a) = at {
                let c = screen(a);
                fp.circle(c, 5., th.surface, Stroke::new(2.0_f32, th.accent));
                fp.circle_filled(c, 2., th.accent);
            }
        }
        match &self.ed.gesture {
            Gesture::Marquee { from, to, .. } => {
                let m = Rect::from_two_pos(screen(*from), screen(*to));
                fp.rect(m, 3, fade(th.accent, 0.07), Stroke::new(1.0_f32, fade(th.accent, 0.75)), StrokeKind::Middle);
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
            Gesture::Create { kind: FRAME, from, to, .. } => frame::preview(&fp, Rect::from_two_pos(screen(*from), screen(*to)), z),
            Gesture::Create { kind, from, to, binds } => {
                let mut o = Item::new(0, *kind, 0., 0., String::new());
                o.pen = self.ed.shape_pen;
                if *kind == ARROW {
                    o.fill = self.ed.arrow;
                    o.route = self.ed.route;
                    o.set_ends(*from, *to);
                    o.binds = *binds;
                    let boxes = links::boxes(&self.data.items);
                    links::reroute(&mut o, &|i| boxes.get(&i).copied());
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
            fp.line_segment([a, b], Stroke::new(1.0_f32, th.danger));
            for c in [a, b] {
                for d in [vec2(3., 3.), vec2(3., -3.)] {
                    fp.line_segment([c - d, c + d], Stroke::new(1.0_f32, th.danger));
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
                fp.line_segment([w[0].0, w[1].0], Stroke::new(5. * fade + 1., th.muted.gamma_multiply(0.35 * fade)));
            }
            ctx.request_repaint();
        }
        if tool == ERASER && live && !self.ed.middle {
            fp.circle(pointer, 7., fade(th.surface, 0.6), Stroke::new(1.3_f32, th.muted));
        }
        let pill_rects: Vec<(Rect, (u64, u64))> = pills.iter().map(|(r, l, ..)| (*r, *l)).collect();
        self.paint_find(&fp, origin, &pill_rects);
        let kinds: HashMap<u64, usize> = self.data.items.iter().map(|o| (o.id, o.kind)).collect();
        flow::overlay(&cp, &mut self.crew, &rects, &kinds, z, ctx.input(|i| i.time));

        // Link labels sit above the items; the one being edited becomes a field.
        let editing_label = self.ed.label.as_ref().map(|l| l.0);
        for (pill, l, s, _) in &pills {
            if editing_label != Some(*l) && work.intersects(*pill) {
                links::paint_label(&fp, pill.center(), s, z, self.ed.link == Some(*l) || link_hover == Some(*l));
            }
        }
        self.label_field(ui, &rects, z, work);
        for (id, frame) in locked {
            // Tucked inside the frame's corner, clear of the group handles.
            let c = frame.right_top() + vec2(-12., 12.);
            if !work.contains(c) {
                continue;
            }
            if Btn::icon("lock")
                .tone(theme::Tone::Soft)
                .tip("Locked")
                .hint("Click to unlock")
                .key("Shift+L")
                .radius(10)
                .sizes(11., 12.)
                .id(("unlock", id))
                .show(ui, Rect::from_center_size(c, vec2(20., 20.)))
                .clicked()
            {
                if let Some(o) = self.item_mut(id) {
                    o.locked = false;
                    self.dirty = true;
                    self.notice = "Unlocked".into();
                }
            }
        }
        if many {
            self.selection_toolbar(ui, group, work, ctx);
        }
        if let Some(c) = self.ed.link.and_then(|(a, b)| Some(links::link_ctrl(*rects.get(&a)?, *rects.get(&b)?))) {
            self.link_toolbar(ui, links::bezier(&c, 0.5), work, ctx);
        }
        self.style_panel(ui, r, ctx);
        self.chrome(ui, r, ctx);
    }
    /// Select a Folio link (clears the item selection).
    fn choose_link_line(&mut self, l: (u64, u64)) {
        self.ed.selected.clear();
        self.ed.link = Some(l);
        self.ed.label = None;
        self.end_edit();
    }
    /// The link label editor: Enter or a click elsewhere keeps the text, Escape cancels.
    fn label_field(&mut self, ui: &mut Ui, rects: &HashMap<u64, Rect>, z: f32, work: Rect) {
        let Some((l, mut text, focus)) = self.ed.label.take() else { return };
        let (Some(ra), Some(rb)) = (rects.get(&l.0), rects.get(&l.1)) else { return };
        let th = t();
        let at = links::bezier(&links::link_ctrl(*ra, *rb), 0.5);
        if !work.contains(at) {
            // Scrolled out of view: keep editing; the field comes back with the link.
            self.ed.label = Some((l, text, focus));
            return;
        }
        let size = links::label_size(z);
        let font = FontId::proportional(size);
        let shown = if text.is_empty() { "Label" } else { &text };
        let w = ui.fonts(|f| f.layout_no_wrap(shown.to_string(), font.clone(), th.ink).size().x) + size * 2.;
        let pill = Rect::from_center_size(at, vec2(w.max(90.), size * 1.9));
        ui.painter().rect(pill, 255, th.surface, Stroke::new(1.6_f32, th.accent), StrokeKind::Middle);
        let id = Id::new("link-label-edit");
        let res = ui.put(
            pill.shrink2(vec2(size * 0.6, 0.)),
            TextEdit::singleline(&mut text)
                .id(id)
                .font(font)
                .text_color(th.ink)
                .hint_text("Label")
                .frame(false)
                .margin(Margin::ZERO)
                .horizontal_align(Align::Center)
                .vertical_align(Align::Center),
        );
        if focus {
            res.request_focus();
        }
        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
        if cancel {
            return;
        }
        if res.lost_focus() || (!focus && !res.has_focus()) {
            if links::set_label(&mut self.data.items, l, &text) {
                self.dirty = true;
            }
            return;
        }
        self.ed.label = Some((l, text, false));
    }
}
/// Snap `p` so the segment from `a` points at a multiple of 15 degrees.
fn angle_snap(a: Pos2, p: Pos2) -> Pos2 {
    let d = p - a;
    let step = std::f32::consts::PI / 12.;
    let ang = (d.y.atan2(d.x) / step).round() * step;
    a + vec2(ang.cos(), ang.sin()) * d.length()
}
