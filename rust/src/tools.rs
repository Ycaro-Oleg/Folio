//! Tools, the dock table, keyboard shortcuts, board edit commands and the style panel.
//!
//! Navigation scheme: the Select tool drags items and draws a marquee on empty paper.
//! Pan with the Hand tool (H), by holding Space, or with the middle mouse button. The
//! wheel zooms around the cursor; Shift+1 fits the board and Shift+2 the selection.
use super::*;
use selection::Gesture;

pub(crate) const SELECT: usize = 0;
pub(crate) const PEN: usize = 1;
pub(crate) const LINK: usize = 2;
pub(crate) const HAND: usize = 3;
pub(crate) const ERASER: usize = 4;
pub(crate) const T_RECT: usize = 5;
pub(crate) const T_ELLIPSE: usize = 6;
pub(crate) const T_ARROW: usize = 7;
pub(crate) const T_TEXT: usize = 8;

/// Item kind a shape tool creates.
pub(crate) fn shape_kind(tool: usize) -> Option<usize> {
    match tool {
        T_RECT => Some(RECT),
        T_ELLIPSE => Some(ELLIPSE),
        T_ARROW => Some(ARROW),
        _ => None,
    }
}
fn shape_tool(kind: usize) -> usize {
    match kind {
        ELLIPSE => T_ELLIPSE,
        ARROW => T_ARROW,
        _ => T_RECT,
    }
}
/// Tools that take over the whole board surface while active.
pub(crate) fn takes_surface(tool: usize) -> bool {
    matches!(tool, PEN | HAND | ERASER | T_RECT | T_ELLIPSE | T_ARROW | T_TEXT)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Dock {
    Tool(usize),
    Shapes,
    New(usize),
    Import,
}
/// Dock buttons, left to right.
pub(crate) const DOCK: [(&str, &str, Dock); 10] = [
    ("mouse-pointer-2", "Select · V · Ctrl+' grid snap", Dock::Tool(SELECT)),
    ("hand", "Hand · H, or hold Space", Dock::Tool(HAND)),
    ("pencil", "Pen and highlighter · P", Dock::Tool(PEN)),
    ("eraser", "Eraser · E", Dock::Tool(ERASER)),
    ("square", "Shapes · R rectangle, O ellipse, A arrow", Dock::Shapes),
    ("type", "Text · T", Dock::Tool(T_TEXT)),
    ("link-2", "Link two items · L · repeat to remove", Dock::Tool(LINK)),
    ("sticky-note", "New note · N", Dock::New(NOTE)),
    ("notebook-pen", "New sketch · S", Dock::New(SKETCH)),
    ("image-plus", "Import screenshots", Dock::Import),
];
const CLIP: &str = "folio-board:";
/// Width of the floating style panel.
pub(crate) const PANEL_W: f32 = 200.;

impl App {
    /// Spacing of dock buttons: 44 px, tightening in narrow windows so the dock fits.
    pub(crate) fn dock_step(&self, r: Rect) -> f32 {
        let room = self.viewport(r).width() - 24. - 128.;
        (room / DOCK.len() as f32).clamp(34., 44.)
    }
    /// Icon, tooltip and active state of each dock button.
    pub(crate) fn dock_items(&self) -> Vec<(&'static str, &'static str, bool)> {
        DOCK.iter()
            .map(|&(ic, tip, act)| match act {
                Dock::Tool(t) => (
                    if t == PEN && self.ed.pen.marker {
                        "highlighter"
                    } else {
                        ic
                    },
                    tip,
                    self.tool == t,
                ),
                Dock::Shapes => (
                    model::glyph(self.ed.shape),
                    tip,
                    shape_kind(self.tool).is_some(),
                ),
                _ => (ic, tip, false),
            })
            .collect()
    }
    pub(crate) fn dock_press(&mut self, i: usize, ctx: &Context) {
        self.reset();
        match DOCK[i].2 {
            Dock::Tool(t) => self.set_tool(t),
            Dock::Shapes => self.set_tool(shape_tool(self.ed.shape)),
            Dock::New(k) => {
                let _ = self.add(k, ctx);
            }
            Dock::Import => self.pick(ctx),
        }
    }
    pub(crate) fn set_tool(&mut self, t: usize) {
        self.tool = t;
        self.ed.gesture = Gesture::Idle;
        self.end_edit();
        if let Some(k) = shape_kind(t) {
            self.ed.shape = k;
        }
        if matches!(t, PEN | ERASER | LINK) || shape_kind(t).is_some() {
            self.ed.selected.clear();
        }
        if t == LINK {
            self.notice = "Choose two items · repeat a pair to unlink".into();
        }
        if t != SELECT {
            self.focus = self.focus.filter(|_| t == HAND);
        }
    }
    /// True when keystrokes belong to the board (no terminal, text field or dialog has them).
    pub(crate) fn board_keys(&self, ctx: &Context) -> bool {
        self.dialog.is_none()
            && self.pending.is_none()
            && !ctx.wants_keyboard_input()
            && self
                .focus
                .and_then(|id| self.terms.get(&id))
                .is_none_or(|t| t.ended)
    }
    pub(crate) fn shortcuts(&mut self, ctx: &Context, r: Rect) {
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Copy => {
                    self.copy_selected(ctx);
                }
                Event::Cut => {
                    if self.copy_selected(ctx) > 0 {
                        self.delete_selected();
                    }
                }
                Event::Paste(s) => self.paste(ctx, &s),
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat,
                    modifiers: m,
                } => {
                    let is = |k: Key| key == k || physical_key == Some(k);
                    if m.alt {
                        continue;
                    }
                    if m.command {
                        if is(Key::Z) && m.shift || is(Key::Y) {
                            self.undo(ctx, true);
                        } else if is(Key::Z) {
                            self.undo(ctx, false);
                        } else if is(Key::D) {
                            self.duplicate(ctx);
                        } else if is(Key::A) {
                            self.ed.selected = self.data.items.iter().map(|o| o.id).collect();
                            self.focus = None;
                        } else if key == Key::Quote {
                            self.ed.grid = !self.ed.grid;
                            self.notice = if self.ed.grid {
                                "Grid snap on · Ctrl+' to turn off"
                            } else {
                                "Grid snap off"
                            }
                            .into();
                        }
                        continue;
                    }
                    let step = if self.ed.grid {
                        selection::GRID
                    } else if m.shift {
                        10.
                    } else {
                        1.
                    };
                    match key {
                        Key::Delete | Key::Backspace => self.delete_selected(),
                        Key::ArrowLeft => self.nudge(vec2(-step, 0.)),
                        Key::ArrowRight => self.nudge(vec2(step, 0.)),
                        Key::ArrowUp => self.nudge(vec2(0., -step)),
                        Key::ArrowDown => self.nudge(vec2(0., step)),
                        Key::Escape => self.escape(),
                        Key::Enter => {
                            if let [id] = self.ed.selected[..] {
                                if self.data.items.iter().any(|o| o.id == id && o.is_shape() && o.kind != DRAWING) {
                                    self.ed.editing = Some(id);
                                    self.ed.focus_edit = true;
                                }
                            }
                        }
                        Key::OpenBracket => self.restack(false),
                        Key::CloseBracket => self.restack(true),
                        _ if m.shift && (is(Key::Num1) || key == Key::Exclamationmark) => {
                            self.fit(r)
                        }
                        _ if m.shift && is(Key::Num2) => self.zoom_selection(r),
                        _ if repeat || m.shift => {}
                        Key::V => self.set_tool(SELECT),
                        Key::H => self.set_tool(HAND),
                        Key::P => self.set_tool(PEN),
                        Key::E => self.set_tool(ERASER),
                        Key::L => {
                            self.reset();
                            self.set_tool(LINK)
                        }
                        Key::R => self.set_tool(T_RECT),
                        Key::O => self.set_tool(T_ELLIPSE),
                        Key::A => self.set_tool(T_ARROW),
                        Key::T => self.set_tool(T_TEXT),
                        Key::N => {
                            let _ = self.add(NOTE, ctx);
                        }
                        Key::S => {
                            let _ = self.add(SKETCH, ctx);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    /// Escape cancels a gesture, then clears the selection, then returns to Select.
    fn escape(&mut self) {
        match std::mem::take(&mut self.ed.gesture) {
            Gesture::Move { start, .. } => {
                for (id, x, y) in start {
                    if let Some(o) = self.data.items.iter_mut().find(|o| o.id == id) {
                        o.x = x;
                        o.y = y;
                    }
                }
            }
            Gesture::Resize { orig, .. } => {
                if let Some(o) = self.data.items.iter_mut().find(|o| o.id == orig.id) {
                    *o = orig;
                }
            }
            Gesture::Marquee { base, .. } => self.ed.selected = base,
            Gesture::Idle => {
                if !self.ed.selected.is_empty() {
                    self.ed.selected.clear();
                } else {
                    self.tool = SELECT;
                }
            }
            _ => {}
        }
        self.ed.erasing.clear();
        self.ed.guides.clear();
    }
    pub(crate) fn undo(&mut self, ctx: &Context, redo: bool) {
        self.ed.gesture = Gesture::Idle;
        self.ed.editing = None;
        let snap = if redo {
            self.ed.history.redo(&self.data)
        } else {
            self.ed.history.undo(&self.data)
        };
        let Some(snap) = snap else {
            self.notice = if redo { "Nothing to redo" } else { "Nothing to undo" }.into();
            return;
        };
        let images = |b: &Book| {
            let mut v: Vec<u64> = b.items.iter().filter(|o| o.kind == IMAGE).map(|o| o.id).collect();
            v.sort_unstable();
            v
        };
        let before = images(&self.data);
        let terms = &self.terms;
        history::apply(&mut self.data, snap, &|id| terms.get(&id).is_some_and(|t| !t.ended));
        self.ed.history.settle(&self.data);
        if images(&self.data) != before {
            self.load_images(ctx);
        }
        let alive: Vec<u64> = self.data.items.iter().map(|o| o.id).collect();
        self.ed.selected.retain(|id| alive.contains(id));
        self.focus = self.focus.filter(|id| alive.contains(id));
        self.source = self.source.filter(|id| alive.contains(id));
        self.notice.clear();
        self.dirty = true;
    }
    pub(crate) fn delete_selected(&mut self) {
        let ids = std::mem::take(&mut self.ed.selected);
        let kinds: HashMap<u64, usize> = self.data.items.iter().map(|o| (o.id, o.kind)).collect();
        let terms: Vec<u64> = ids.iter().copied().filter(|id| kinds.get(id).is_some_and(|k| *k < SKETCH)).collect();
        let gone: Vec<u64> = ids.iter().copied().filter(|id| kinds.get(id).is_some_and(|k| *k >= SKETCH)).collect();
        if !gone.is_empty() {
            self.data.items.retain(|o| !gone.contains(&o.id));
            self.data.links.retain(|(a, b)| !gone.contains(a) && !gone.contains(b));
            self.focus = self.focus.filter(|id| !gone.contains(id));
            self.source = None;
            self.dirty = true;
            self.notice = format!(
                "Removed {} item{} · Ctrl+Z restores",
                gone.len(),
                if gone.len() == 1 { "" } else { "s" }
            );
        }
        if let Some(&t) = terms.first() {
            // Terminals end a live process: keep the explicit confirmation.
            self.ed.selected = terms.clone();
            self.notice.clear();
            self.dialog = Some(Dialog::Close(t));
        }
    }
    fn chosen(&self) -> (Vec<Item>, Vec<(u64, u64)>) {
        let items: Vec<Item> = self
            .data
            .items
            .iter()
            .filter(|o| self.ed.is(o.id) && o.kind >= SKETCH)
            .cloned()
            .collect();
        let ids: Vec<u64> = items.iter().map(|o| o.id).collect();
        let links = self
            .data
            .links
            .iter()
            .copied()
            .filter(|(a, b)| ids.contains(a) && ids.contains(b))
            .collect();
        (items, links)
    }
    /// Copy the selection (terminals stay put) to the system clipboard and the board clipboard.
    pub(crate) fn copy_selected(&mut self, ctx: &Context) -> usize {
        let (items, links) = self.chosen();
        if items.is_empty() {
            if !self.ed.selected.is_empty() {
                self.notice = "Terminals are not copied".into();
            }
            return 0;
        }
        let n = items.len();
        let payload = serde_json::json!({ "items": items, "links": links });
        ctx.copy_text(format!("{CLIP}{payload}"));
        self.ed.clip = Some((items, links));
        self.ed.pastes = 0;
        self.notice = format!("Copied {n} item{}", if n == 1 { "" } else { "s" });
        n
    }
    pub(crate) fn duplicate(&mut self, ctx: &Context) {
        let (items, links) = self.chosen();
        if !items.is_empty() {
            self.place(ctx, items, links, vec2(28., 28.));
        }
    }
    /// Paste board items copied from Folio, or plain text as a text label.
    pub(crate) fn paste(&mut self, ctx: &Context, text: &str) {
        if let Some(json) = text.strip_prefix(CLIP) {
            let parsed: Option<(Vec<Item>, Vec<(u64, u64)>)> = serde_json::from_str::<serde_json::Value>(json)
                .ok()
                .and_then(|v| {
                    Some((
                        serde_json::from_value(v.get("items")?.clone()).ok()?,
                        serde_json::from_value(v.get("links")?.clone()).ok()?,
                    ))
                });
            if let Some((items, links)) = parsed.or_else(|| self.ed.clip.clone()) {
                self.ed.pastes += 1;
                let d = 28. * self.ed.pastes as f32;
                self.place(ctx, items, links, vec2(d, d));
            }
            return;
        }
        let body: String = text.trim().chars().take(4000).collect();
        if body.is_empty() {
            return;
        }
        let at = self.pointer_world(ctx).unwrap_or_else(|| (-self.pan / self.z).to_pos2());
        let mut o = Item::new(self.data.next, TEXT, at.x, at.y, self.data.folder.clone());
        o.pen = self.ed.text_pen;
        o.body = body;
        let size = shapes::text_box(ctx, &o);
        o.w = size.x;
        o.h = size.y;
        o.x -= o.w / 2.;
        o.y -= o.h / 2.;
        self.data.next += 1;
        self.ed.selected = vec![o.id];
        self.data.items.push(o);
        self.dirty = true;
    }
    /// Board position under the pointer, when it is over the board.
    pub(crate) fn pointer_world(&self, ctx: &Context) -> Option<Pos2> {
        let r = ctx.screen_rect();
        let view = self.viewport(r);
        let origin = view.center() - vec2(0., 14.) + self.pan;
        ctx.pointer_hover_pos()
            .filter(|p| view.contains(*p) && p.y > 58.)
            .map(|p| ((p - origin) / self.z).to_pos2())
    }
    /// Add copies of `items` (new ids, offset by `d`), with the links among them.
    fn place(&mut self, ctx: &Context, items: Vec<Item>, links: Vec<(u64, u64)>, d: Vec2) {
        let mut map = HashMap::new();
        let mut fresh = vec![];
        for mut o in items {
            if o.kind < SKETCH {
                continue;
            }
            let old = o.id;
            let src = o.asset();
            o.id = self.data.next;
            if o.kind == IMAGE {
                while o.asset().exists() {
                    o.id += 1;
                }
                if fs::copy(&src, o.asset()).is_err() {
                    continue;
                }
                if let Ok(img) = image::open(o.asset()) {
                    self.lib.images.insert(o.id, context::texture(ctx, img));
                }
            }
            self.data.next = o.id + 1;
            o.x += d.x;
            o.y += d.y;
            map.insert(old, o.id);
            fresh.push(o.id);
            self.data.items.push(o);
        }
        for (a, b) in links {
            if let (Some(&a), Some(&b)) = (map.get(&a), map.get(&b)) {
                self.data.links.push((a, b));
            }
        }
        if !fresh.is_empty() {
            self.ed.selected = fresh;
            self.focus = None;
            self.dirty = true;
            self.notice.clear();
        }
    }
    pub(crate) fn nudge(&mut self, d: Vec2) {
        for o in self.data.items.iter_mut().filter(|o| self.ed.selected.contains(&o.id)) {
            o.x += d.x;
            o.y += d.y;
            self.dirty = true;
        }
    }
    /// Bring the selection to the front or send it to the back.
    fn restack(&mut self, front: bool) {
        let (mut sel, rest): (Vec<Item>, Vec<Item>) = std::mem::take(&mut self.data.items)
            .into_iter()
            .partition(|o| self.ed.selected.contains(&o.id));
        self.data.items = if front {
            let mut v = rest;
            v.append(&mut sel);
            v
        } else {
            sel.extend(rest);
            sel
        };
        self.dirty = true;
    }
    /// Camera that frames board rect `b` in the viewport.
    pub(crate) fn framing(&self, r: Rect, b: Rect, max: f32) -> (Vec2, f32) {
        let v = self.viewport(r);
        let z = ((v.width() - 90.) / b.width().max(1.))
            .min((v.height() - 175.) / b.height().max(1.))
            .clamp(0.28, max);
        (-b.center().to_vec2() * z, z)
    }
    fn zoom_selection(&mut self, r: Rect) {
        let b = selection::bounds(&self.data.items, &self.ed.selected);
        if b.is_positive() {
            self.ed.goal = Some(self.framing(r, b, 2.));
        } else {
            self.fit(r);
        }
    }

    /// Floating style panel for the pen, shape and text tools or the selected shapes.
    pub(crate) fn style_panel(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let selected: Vec<usize> = self
            .data
            .items
            .iter()
            .filter(|o| self.ed.is(o.id) && o.is_shape())
            .map(|o| o.kind)
            .collect();
        enum Mode {
            Pen,
            Shape(usize),
            Text,
            Selection,
        }
        let mode = match self.tool {
            PEN => Some(Mode::Pen),
            T_TEXT => Some(Mode::Text),
            t if shape_kind(t).is_some() => Some(Mode::Shape(shape_kind(t).unwrap())),
            SELECT if !selected.is_empty() => Some(Mode::Selection),
            _ => None,
        };
        let t = ctx.animate_bool_with_time(Id::new("style-panel"), mode.is_some(), 0.14);
        let Some(mode) = mode else { return };
        if t <= 0. {
            return;
        }
        let view = self.viewport(r);
        let shape_row = matches!(mode, Mode::Shape(_));
        let fills = match mode {
            Mode::Shape(_) => true,
            Mode::Selection => selected.iter().any(|k| matches!(*k, RECT | ELLIPSE | ARROW)),
            Mode::Pen => true,
            Mode::Text => false,
        };
        let rows = 2 + shape_row as usize;
        let size = vec2(PANEL_W, 34. + 34. * rows as f32 + 8.);
        let panel = Rect::from_min_size(
            pos2(view.right() - 18. - size.x, 124. - (1. - t) * 8.),
            size,
        );
        ui.scope(|ui| {
            ui.multiply_opacity(t);
            let p = ui.painter().clone();
            surface(&p, panel, 16, CARD, LINE);
            // The panel is solid: the board under it does not react.
            ui.interact(panel, Id::new("style-panel-bg"), Sense::click_and_drag());
            // What the panel edits right now.
            let (pen, fill) = match mode {
                Mode::Pen => (self.ed.pen, 0),
                Mode::Shape(k) => (self.ed.shape_pen, if k == ARROW { self.ed.arrow } else { self.ed.fill }),
                Mode::Text => (self.ed.text_pen, 0),
                Mode::Selection => {
                    let o = self.data.items.iter().find(|o| self.ed.is(o.id) && o.is_shape()).unwrap();
                    let pen = if o.kind == DRAWING { o.pen_at(0) } else { o.pen };
                    (pen, o.fill)
                }
            };
            let title = match mode {
                Mode::Pen => (if pen.marker { "Highlighter" } else { "Pen" }).to_string(),
                Mode::Shape(k) => Item::new(0, k, 0., 0., String::new()).name().to_string(),
                Mode::Text => "Text".into(),
                Mode::Selection if selected.len() == 1 => {
                    let o = self.data.items.iter().find(|o| self.ed.is(o.id) && o.is_shape()).unwrap();
                    o.name().to_string()
                }
                Mode::Selection => format!("{} selected", selected.len()),
            };
            text(&p, panel.min + vec2(14., 19.), &title, 13., SOFT, true);
            let mut y = panel.top() + 34.;
            let mut change = Change::None;
            if let Mode::Shape(kind) = mode {
                for (i, k) in [RECT, ELLIPSE, ARROW].into_iter().enumerate() {
                    let b = rr(panel.left() + 10. + 60. * i as f32, y, 56., 30.);
                    let tip = match k {
                        RECT => "Rectangle · R",
                        ELLIPSE => "Ellipse · O",
                        _ => "Arrow · A",
                    };
                    let (hit, inner, fg) = chip(ui, b, Id::new(("shape-kind", k)), tip, k == kind, false);
                    icon(&p, inner.center(), model::glyph(k), 16., fg);
                    if hit {
                        self.set_tool(shape_tool(k));
                    }
                }
                y += 34.;
            }
            for c in 0..6u8 {
                let b = Rect::from_center_size(pos2(panel.left() + 25. + 30. * c as f32, y + 15.), vec2(26., 26.));
                let (hit, _, _) = chip(ui, b, Id::new(("ink", c)), ink::INK_NAMES[c as usize], pen.color == c, true);
                let col = if pen.marker {
                    ink::color(Pen { color: c, ..pen })
                } else {
                    ink::INKS[c as usize]
                };
                if pen.marker {
                    p.circle_filled(b.center(), 9., CARD);
                }
                p.circle_filled(b.center(), 8., col);
                if hit {
                    change = Change::Color(c);
                }
            }
            y += 34.;
            for s in 0..3u8 {
                let b = rr(panel.left() + 10. + 30. * s as f32, y, 28., 30.);
                let tip = ["Small · thin", "Medium", "Large · bold"][s as usize];
                let (hit, inner, fg) = chip(ui, b, Id::new(("size", s)), tip, pen.size == s, false);
                let dot = [2.2, 3.6, 5.6][s as usize];
                if matches!(mode, Mode::Text) {
                    text_center(&p, inner.center(), ["S", "M", "L"][s as usize], 12. + 2. * s as f32, fg);
                } else {
                    p.circle_filled(inner.center(), dot, fg);
                }
                if hit {
                    change = Change::Size(s);
                }
            }
            if fills {
                let options: Vec<(&str, &str, Change)> = match mode {
                    Mode::Pen => vec![
                        ("pencil", "Pen", Change::Marker(false)),
                        ("highlighter", "Highlighter", Change::Marker(true)),
                    ],
                    Mode::Shape(ARROW) => vec![
                        ("move-up-right", "Arrow", Change::Fill(0)),
                        ("minus", "Line", Change::Fill(1)),
                        ("move-diagonal", "Both ends", Change::Fill(2)),
                    ],
                    _ => vec![
                        ("square", "Outline", Change::Fill(0)),
                        ("square-dashed", "Tinted fill", Change::Fill(1)),
                        ("square-round-corner", "Solid fill", Change::Fill(2)),
                    ],
                };
                let n = options.len() as f32;
                for (i, (ic, tip, c)) in options.into_iter().enumerate() {
                    let w = (PANEL_W - 20. - 90. - 8.) / n;
                    let b = rr(panel.left() + 108. + w * i as f32, y, w - 2., 30.);
                    let on = match c {
                        Change::Marker(m) => pen.marker == m,
                        Change::Fill(f) => fill == f,
                        _ => false,
                    };
                    let (hit, inner, fg) = chip(ui, b, Id::new(("mode", tip)), tip, on, false);
                    if ic == "square-dashed" {
                        // Tinted fill: a light wash inside an outline.
                        let sq = Rect::from_center_size(inner.center(), vec2(13., 13.));
                        p.rect(sq, 3, shapes::mix(CARD, ink::light(pen), 0.45), Stroke::new(1.6_f32, fg), StrokeKind::Middle);
                    } else if ic == "square-round-corner" {
                        let sq = Rect::from_center_size(inner.center(), vec2(13., 13.));
                        p.rect(sq, 3, if on { CARD } else { ink::ink(pen) }, Stroke::new(1.6_f32, fg), StrokeKind::Middle);
                    } else {
                        icon(&p, inner.center(), ic, 16., fg);
                    }
                    if hit {
                        change = c;
                    }
                }
            }
            self.apply_style(change, &mode_key(&mode));
        });
        fn mode_key(m: &Mode) -> u8 {
            match m {
                Mode::Pen => 0,
                Mode::Shape(k) if *k == ARROW => 4,
                Mode::Shape(_) => 1,
                Mode::Text => 2,
                Mode::Selection => 3,
            }
        }
    }
    fn apply_style(&mut self, c: Change, mode: &u8) {
        if matches!(c, Change::None) {
            return;
        }
        let set = |pen: &mut Pen| match c {
            Change::Color(v) => pen.color = v,
            Change::Size(v) => pen.size = v,
            Change::Marker(v) => pen.marker = v,
            _ => {}
        };
        match mode {
            0 => set(&mut self.ed.pen),
            1 | 4 => {
                set(&mut self.ed.shape_pen);
                if let Change::Fill(f) = c {
                    if *mode == 4 {
                        self.ed.arrow = f
                    } else {
                        self.ed.fill = f
                    }
                }
            }
            2 => set(&mut self.ed.text_pen),
            _ => {
                for o in self.data.items.iter_mut().filter(|o| self.ed.selected.contains(&o.id) && o.is_shape()) {
                    if o.kind == DRAWING {
                        o.styles.resize(o.lines.len(), Pen::default());
                        for s in &mut o.styles {
                            set(s);
                        }
                        o.wrap();
                    } else {
                        set(&mut o.pen);
                        if let Change::Fill(f) = c {
                            if matches!(o.kind, RECT | ELLIPSE | ARROW) {
                                o.fill = f;
                            }
                        }
                    }
                    self.dirty = true;
                }
                // New shapes follow the last style picked.
                match c {
                    Change::Color(v) => {
                        self.ed.shape_pen.color = v;
                        self.ed.text_pen.color = v;
                    }
                    Change::Size(v) => self.ed.shape_pen.size = v,
                    _ => {}
                }
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Change {
    None,
    Color(u8),
    Size(u8),
    Marker(bool),
    Fill(u8),
}
fn text_center(p: &Painter, at: Pos2, s: &str, size: f32, c: Color32) {
    p.text(at, Align2::CENTER_CENTER, s, FontId::new(size, FontFamily::Name("bold".into())), c);
}
/// A compact panel control with pointer, hover, press and keyboard focus feedback.
/// Returns (clicked, content rect, foreground color).
fn chip(ui: &mut Ui, r: Rect, id: Id, tip: &str, active: bool, swatch: bool) -> (bool, Rect, Color32) {
    let res = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui.ctx().animate_bool_with_time(id.with("hover"), res.hovered(), 0.11);
    let down = ui.ctx().animate_bool_with_time(id.with("down"), res.is_pointer_button_down_on(), 0.07);
    let inner = r.shrink(down * 1.5);
    let p = ui.painter();
    if swatch {
        if active {
            p.circle_stroke(r.center(), 11.5, Stroke::new(2.0_f32, GREEN));
        } else if hover > 0. {
            p.circle_stroke(r.center(), 11.5 - down, Stroke::new(1.5_f32, LINE.gamma_multiply(hover)));
        }
    } else {
        p.rect_filled(
            inner,
            9,
            if active {
                GREEN
            } else {
                Color32::from_black_alpha((hover * 17.) as u8)
            },
        );
        if active && hover > 0. {
            p.rect_filled(inner, 9, Color32::from_white_alpha((hover * 25.) as u8));
        }
    }
    if res.has_focus() {
        p.rect_stroke(r.expand(1.), 10, Stroke::new(1.5_f32, GREEN), StrokeKind::Outside);
    }
    let clicked = res.clicked();
    if !tip.is_empty() {
        res.on_hover_text(tip);
    }
    (clicked, inner, if active && !swatch { CARD } else { INK })
}
