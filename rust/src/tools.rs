//! Tools, the dock table, keyboard shortcuts, board edit commands and the style panel.
//!
//! Navigation scheme: the Select tool drags items and draws a marquee on empty paper.
//! Pan with the Hand tool (H), by holding Space, or with the middle mouse button. The
//! wheel zooms around the cursor; Shift+1 fits the board and Shift+2 the selection.
use super::*;
use selection::{Align, Gesture};
use theme::{Btn, Tone};

pub(crate) const SELECT: usize = 0;
pub(crate) const PEN: usize = 1;
pub(crate) const LINK: usize = 2;
pub(crate) const HAND: usize = 3;
pub(crate) const ERASER: usize = 4;
pub(crate) const T_RECT: usize = 5;
pub(crate) const T_ELLIPSE: usize = 6;
pub(crate) const T_ARROW: usize = 7;
pub(crate) const T_TEXT: usize = 8;
/// Frame tool (frame.rs): drag to frame an area, click for a default frame.
pub(crate) const T_FRAME: usize = 9;

/// Item kind a shape tool creates.
pub(crate) fn shape_kind(tool: usize) -> Option<usize> {
    match tool {
        T_RECT => Some(RECT),
        T_ELLIPSE => Some(ELLIPSE),
        T_ARROW => Some(ARROW),
        _ => None,
    }
}
pub(crate) fn shape_tool(kind: usize) -> usize {
    match kind {
        ELLIPSE => T_ELLIPSE,
        ARROW => T_ARROW,
        _ => T_RECT,
    }
}
/// Tools that take over the whole board surface while active.
pub(crate) fn takes_surface(tool: usize) -> bool {
    matches!(tool, PEN | HAND | ERASER | T_RECT | T_ELLIPSE | T_ARROW | T_TEXT | T_FRAME)
}

const CLIP: &str = "folio-board:";
/// Width of the floating style panel.
pub(crate) const PANEL_W: f32 = 200.;

/// Commands that arrange the selection, shared by the selection toolbar, the command
/// palette and the keyboard (tldraw's Alt keys).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Arrange {
    Align(Align),
    /// Equal gaps; true for horizontal.
    Spread(bool),
    /// Lock or unlock the selection.
    Lock,
}
pub(crate) struct ArrangeItem {
    pub act: Arrange,
    pub icon: &'static str,
    pub name: &'static str,
    pub key: &'static str,
    /// Extra palette search words.
    pub words: &'static str,
}
/// Toolbar order; separators fall between the groups of three, three and two.
pub(crate) const ARRANGE: &[ArrangeItem] = &[
    ArrangeItem { act: Arrange::Align(Align::Left), icon: "align-start-vertical", name: "Align left", key: "Alt+A", words: "arrange edges" },
    ArrangeItem { act: Arrange::Align(Align::Center), icon: "align-center-vertical", name: "Align centers", key: "Alt+H", words: "arrange horizontal middle" },
    ArrangeItem { act: Arrange::Align(Align::Right), icon: "align-end-vertical", name: "Align right", key: "Alt+D", words: "arrange edges" },
    ArrangeItem { act: Arrange::Align(Align::Top), icon: "align-start-horizontal", name: "Align top", key: "Alt+W", words: "arrange edges" },
    ArrangeItem { act: Arrange::Align(Align::Middle), icon: "align-center-horizontal", name: "Align middles", key: "Alt+V", words: "arrange vertical center" },
    ArrangeItem { act: Arrange::Align(Align::Bottom), icon: "align-end-horizontal", name: "Align bottom", key: "Alt+S", words: "arrange edges" },
    ArrangeItem { act: Arrange::Spread(true), icon: "align-horizontal-distribute-center", name: "Distribute horizontally", key: "Alt+Shift+H", words: "spread space evenly gaps" },
    ArrangeItem { act: Arrange::Spread(false), icon: "align-vertical-distribute-center", name: "Distribute vertically", key: "Alt+Shift+V", words: "spread space evenly gaps" },
    ArrangeItem { act: Arrange::Lock, icon: "lock", name: "Lock", key: "Shift+L", words: "pin freeze unlock protect" },
];

impl App {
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
    /// Whether an arrange command applies to the current selection.
    pub(crate) fn arrange_ready(&self, a: Arrange) -> bool {
        let free = self
            .data
            .items
            .iter()
            .filter(|o| self.ed.is(o.id) && !o.locked && !selection::follows(o))
            .count();
        match a {
            Arrange::Align(_) => self.ed.selected.len() >= 2 && free >= 1,
            Arrange::Spread(_) => free >= 3,
            Arrange::Lock => !self.ed.selected.is_empty(),
        }
    }
    /// True when every selected item is locked (Lock then unlocks).
    pub(crate) fn selection_locked(&self) -> bool {
        let mut any = false;
        for o in self.data.items.iter().filter(|o| self.ed.is(o.id)) {
            if !o.locked {
                return false;
            }
            any = true;
        }
        any
    }
    /// Palette rows for the arrange commands that apply now: (command, title, icon, key, words).
    pub(crate) fn arrange_commands(&self) -> Vec<(Arrange, String, &'static str, &'static str, &'static str)> {
        ARRANGE
            .iter()
            .filter(|a| self.arrange_ready(a.act))
            .map(|a| match a.act {
                Arrange::Lock if self.selection_locked() => (a.act, "Unlock selection".into(), "lock-open", a.key, a.words),
                Arrange::Lock => (a.act, "Lock selection".into(), a.icon, a.key, a.words),
                _ => (a.act, a.name.to_string(), a.icon, a.key, a.words),
            })
            .collect()
    }
    /// Align, distribute, lock or unlock the selection (one undo step).
    pub(crate) fn arrange(&mut self, a: Arrange) {
        if !self.arrange_ready(a) {
            self.notice = match a {
                Arrange::Spread(_) => "Select three or more unlocked items to distribute",
                Arrange::Align(_) => "Select two or more items to align",
                Arrange::Lock => "Select something to lock",
            }
            .into();
            return;
        }
        let ids = self.ed.selected.clone();
        // Frames carry what is inside them (measured before anything moves).
        let carried = frame::before_arrange(&self.data.items, &ids);
        let changed = match a {
            Arrange::Align(how) => selection::align(&mut self.data.items, &ids, how),
            Arrange::Spread(h) => selection::distribute(&mut self.data.items, &ids, h),
            Arrange::Lock => {
                let lock = !self.selection_locked();
                for o in self.data.items.iter_mut().filter(|o| ids.contains(&o.id)) {
                    o.locked = lock;
                }
                self.notice = if lock {
                    format!("Locked {} · Shift+L unlocks", if ids.len() == 1 { "1 item".into() } else { format!("{} items", ids.len()) })
                } else {
                    "Unlocked".into()
                };
                true
            }
        };
        frame::after_arrange(&mut self.data.items, carried);
        if changed {
            self.dirty = true;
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
                    if m.alt && m.command && is(Key::F) {
                        if !repeat {
                            self.frame_selection();
                        }
                        continue;
                    }
                    if m.alt {
                        // Arrange keys (as in tldraw): Alt+A/H/D align left, centers, right;
                        // Alt+W/V/S top, middles, bottom; Alt+Shift+H/V distribute.
                        if !m.command && !repeat {
                            let act = match () {
                                _ if is(Key::H) && m.shift => Some(Arrange::Spread(true)),
                                _ if is(Key::V) && m.shift => Some(Arrange::Spread(false)),
                                _ if m.shift => None,
                                _ if is(Key::A) => Some(Arrange::Align(Align::Left)),
                                _ if is(Key::H) => Some(Arrange::Align(Align::Center)),
                                _ if is(Key::D) => Some(Arrange::Align(Align::Right)),
                                _ if is(Key::W) => Some(Arrange::Align(Align::Top)),
                                _ if is(Key::V) => Some(Arrange::Align(Align::Middle)),
                                _ if is(Key::S) => Some(Arrange::Align(Align::Bottom)),
                                _ => None,
                            };
                            if let Some(a) = act {
                                self.arrange(a);
                            }
                        }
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
                        Key::Enter if self.ed.link.is_some() => self.edit_label(),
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
                        _ if m.shift && is(Key::L) && !repeat => self.arrange(Arrange::Lock),
                        _ if m.shift && is(Key::F) && !repeat => self.next_frame(r),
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
                        Key::F => self.set_tool(T_FRAME),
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
        let restore = |items: &mut Vec<Item>, orig: Item| {
            if let Some(o) = items.iter_mut().find(|o| o.id == orig.id) {
                *o = orig;
            }
        };
        match std::mem::take(&mut self.ed.gesture) {
            Gesture::Move { start, binds, .. } => {
                for (id, x, y) in start {
                    if let Some(o) = self.data.items.iter_mut().find(|o| o.id == id) {
                        o.x = x;
                        o.y = y;
                    }
                }
                for (id, b) in binds {
                    if let Some(o) = self.data.items.iter_mut().find(|o| o.id == id) {
                        o.binds = b;
                    }
                }
            }
            Gesture::Resize { orig, .. } | Gesture::Endpoint { orig, .. } => restore(&mut self.data.items, orig),
            Gesture::GroupResize { orig, .. } => {
                for o in orig {
                    restore(&mut self.data.items, o);
                }
            }
            Gesture::Marquee { base, .. } => self.ed.selected = base,
            Gesture::Idle => {
                if self.ed.link.is_some() {
                    self.ed.link = None;
                } else if !self.ed.selected.is_empty() {
                    self.ed.selected.clear();
                } else {
                    self.tool = SELECT;
                }
            }
            _ => {}
        }
        self.ed.bind_hint = None;
        self.ed.erasing.clear();
        self.ed.guides.clear();
    }
    /// Start editing the selected link's label.
    pub(crate) fn edit_label(&mut self) {
        if let Some(l) = self.ed.link {
            let text = links::label_of(&self.data.items, l).unwrap_or_default().to_string();
            self.ed.label = Some((l, text, true));
        }
    }
    /// Remove the selected link (undoable).
    pub(crate) fn remove_link(&mut self) {
        if let Some(l) = self.ed.link.take() {
            self.data.links.retain(|v| *v != l);
            links::prune_labels(&mut self.data.items, &self.data.links);
            self.ed.label = None;
            self.ed.hover_link = None;
            self.notice = "Link removed · Ctrl+Z restores".into();
            self.dirty = true;
        }
    }
    pub(crate) fn undo(&mut self, ctx: &Context, redo: bool) {
        self.ed.gesture = Gesture::Idle;
        self.ed.editing = None;
        self.ed.label = None;
        self.ed.bind_hint = None;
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
        let links = &self.data.links;
        self.ed.link = self.ed.link.filter(|l| links.contains(l));
        self.notice.clear();
        self.dirty = true;
    }
    pub(crate) fn delete_selected(&mut self) {
        if self.ed.link.is_some() {
            self.remove_link();
            return;
        }
        let mut ids = std::mem::take(&mut self.ed.selected);
        let locked: Vec<u64> = self.data.items.iter().filter(|o| o.locked && ids.contains(&o.id)).map(|o| o.id).collect();
        if !locked.is_empty() {
            ids.retain(|id| !locked.contains(id));
            self.ed.selected = locked;
            self.notice = "Locked items stay · Shift+L unlocks".into();
        }
        let kinds: HashMap<u64, usize> = self.data.items.iter().map(|o| (o.id, o.kind)).collect();
        let terms: Vec<u64> = ids.iter().copied().filter(|id| kinds.get(id).is_some_and(|k| *k < SKETCH)).collect();
        let gone: Vec<u64> = ids.iter().copied().filter(|id| kinds.get(id).is_some_and(|k| *k >= SKETCH)).collect();
        let frame_note = self.frame_delete_notice(&gone);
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
            if let Some(n) = frame_note {
                self.notice = n;
            }
        }
        if let Some(&t) = terms.first() {
            // Terminals end a live process: keep the explicit confirmation.
            self.ed.selected = terms.clone();
            self.notice.clear();
            self.dialog = Some(Dialog::Close(t));
        }
    }
    fn chosen(&self) -> (Vec<Item>, Vec<(u64, u64)>) {
        // A frame comes with everything inside it.
        let roots: Vec<u64> = self.data.items.iter().filter(|o| o.kind == FRAME && self.ed.is(o.id)).map(|o| o.id).collect();
        let inside = frame::descendants(&self.data.items, &roots);
        let items: Vec<Item> = self
            .data
            .items
            .iter()
            .filter(|o| (self.ed.is(o.id) || inside.contains(&o.id)) && o.kind >= SKETCH)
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
            let d = frame::beside(&items).unwrap_or(vec2(28., 28.));
            self.place(ctx, items, links, d);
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
                let d = frame::beside(&items).unwrap_or(vec2(28., 28.)) * self.ed.pastes as f32;
                self.place(ctx, items, links, d);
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
        // Copies keep arrow bindings and link labels among themselves; an arrow end whose item
        // was not copied stays where it is, free.
        for o in self.data.items.iter_mut().filter(|o| fresh.contains(&o.id)) {
            for b in o.binds.iter_mut() {
                *b = b.and_then(|b| map.get(&b.to).map(|&to| Bind { to, ..b }));
            }
            o.link_labels = std::mem::take(&mut o.link_labels)
                .into_iter()
                .filter_map(|(to, s)| map.get(&to).map(|&to| (to, s)))
                .collect();
        }
        if !fresh.is_empty() {
            self.ed.selected = fresh;
            self.focus = None;
            self.dirty = true;
            self.notice.clear();
        }
    }
    pub(crate) fn nudge(&mut self, d: Vec2) {
        let mut ids = self.ed.selected.clone();
        // Unlocked frames carry what is inside them, locked or not.
        let roots: Vec<u64> = self.data.items.iter().filter(|o| o.kind == FRAME && !o.locked && ids.contains(&o.id)).map(|o| o.id).collect();
        let inside = frame::descendants(&self.data.items, &roots);
        ids.extend(inside.iter().copied().filter(|id| !ids.contains(id)).collect::<Vec<_>>());
        let (mut locked, mut moved) = (false, false);
        for o in self.data.items.iter_mut().filter(|o| ids.contains(&o.id)) {
            if o.locked && !inside.contains(&o.id) {
                locked = true;
                continue;
            }
            // A nudged arrow detaches from items that stay behind.
            for b in o.binds.iter_mut() {
                if b.is_some_and(|b| !ids.contains(&b.to)) {
                    *b = None;
                }
            }
            o.x += d.x;
            o.y += d.y;
            moved = true;
        }
        self.dirty |= moved;
        if locked && !moved {
            self.notice = "Locked · Shift+L unlocks".into();
        }
    }
    /// Bring the selection to the front or send it to the back.
    pub(crate) fn restack(&mut self, front: bool) {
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
    pub(crate) fn zoom_selection(&mut self, r: Rect) {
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
            .filter(|o| self.ed.is(o.id) && o.is_shape() && o.kind != FRAME)
            .map(|o| o.kind)
            .collect();
        let mode = match self.tool {
            PEN => Some(Mode::Pen),
            T_TEXT => Some(Mode::Text),
            t if shape_kind(t).is_some() => Some(Mode::Shape(shape_kind(t).unwrap())),
            SELECT if !selected.is_empty() => Some(Mode::Selection),
            _ => None,
        };
        let shown = motion::fade(ctx, Id::new("style-panel"), mode.is_some(), 0.14);
        let Some(mode) = mode else { return };
        if shown <= 0. {
            return;
        }
        let th = t();
        let view = self.viewport(r);
        let arrows = !selected.is_empty() && selected.iter().all(|k| *k == ARROW);
        let shape_row = matches!(mode, Mode::Shape(_));
        let route_row = matches!(mode, Mode::Shape(ARROW)) || (matches!(mode, Mode::Selection) && arrows);
        let fills = match mode {
            Mode::Shape(_) => true,
            Mode::Selection => selected.iter().any(|k| matches!(*k, RECT | ELLIPSE | ARROW)),
            Mode::Pen => true,
            Mode::Text => false,
        };
        let rows = 2 + shape_row as usize + route_row as usize;
        let size = vec2(PANEL_W, 34. + 34. * rows as f32 + 8.);
        let panel = Rect::from_min_size(pos2(view.right() - 18. - size.x, 124. - (1. - shown) * 8.), size);
        ui.scope(|ui| {
            ui.multiply_opacity(shown);
            let p = ui.painter().clone();
            elevated(&p, panel, 16, th.surface, th.line_soft, 1);
            // The panel is solid: the board under it does not react.
            ui.interact(panel, Id::new("style-panel-bg"), Sense::click_and_drag());
            // What the panel edits right now.
            let first = self.data.items.iter().find(|o| self.ed.is(o.id) && o.is_shape());
            let (pen, fill, route) = match mode {
                Mode::Pen => (self.ed.pen, 0, 0),
                Mode::Shape(k) => (self.ed.shape_pen, if k == ARROW { self.ed.arrow } else { self.ed.fill }, self.ed.route),
                Mode::Text => (self.ed.text_pen, 0, 0),
                Mode::Selection => {
                    let o = first.unwrap();
                    let pen = if o.kind == DRAWING { o.pen_at(0) } else { o.pen };
                    (pen, o.fill, o.route)
                }
            };
            let title = match mode {
                Mode::Pen => (if pen.marker { "Highlighter" } else { "Pen" }).to_string(),
                Mode::Shape(k) => Item::new(0, k, 0., 0., String::new()).name().to_string(),
                Mode::Text => "Text".into(),
                Mode::Selection if selected.len() == 1 => first.unwrap().name().to_string(),
                Mode::Selection => format!("{} selected", selected.len()),
            };
            text(&p, panel.min + vec2(14., 19.), &title, 13., th.muted, true);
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
                    ink::ink(Pen { color: c, ..pen })
                };
                if pen.marker {
                    p.circle_filled(b.center(), 9., th.surface);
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
                    Mode::Shape(ARROW) | Mode::Selection if matches!(mode, Mode::Shape(_)) || arrows => vec![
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
                        p.rect(sq, 3, shapes::mix(th.surface, ink::light(pen), 0.45), Stroke::new(1.6_f32, fg), StrokeKind::Middle);
                    } else if ic == "square-round-corner" {
                        let sq = Rect::from_center_size(inner.center(), vec2(13., 13.));
                        p.rect(sq, 3, if on { th.accent_ink } else { ink::ink(pen) }, Stroke::new(1.6_f32, fg), StrokeKind::Middle);
                    } else {
                        icon(&p, inner.center(), ic, 16., fg);
                    }
                    if hit {
                        change = c;
                    }
                }
            }
            if route_row {
                y += 34.;
                let w = (PANEL_W - 20.) / 2.;
                for (i, (ic, name)) in [("move-up-right", "Straight"), ("spline", "Curved")].into_iter().enumerate() {
                    let b = rr(panel.left() + 10. + w * i as f32, y, w - 2., 30.);
                    let tip = if i == 0 { "Straight connector" } else { "Gentle curve between edges" };
                    let (hit, inner, fg) = chip(ui, b, Id::new(("route", i)), tip, route == i as u8, false);
                    let tw = measure(ctx, name, 12.5, false);
                    let x = inner.center().x - (tw + 22.) / 2.;
                    icon(&p, pos2(x + 8., inner.center().y), ic, 15., fg);
                    text(&p, pos2(x + 22., inner.center().y), name, 12.5, fg, false);
                    if hit {
                        change = Change::Route(i as u8);
                    }
                }
            }
            self.apply_style(change, &mode_key(&mode), arrows);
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
    fn apply_style(&mut self, c: Change, mode: &u8, arrows: bool) {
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
                match c {
                    Change::Fill(f) if *mode == 4 => self.ed.arrow = f,
                    Change::Fill(f) => self.ed.fill = f,
                    Change::Route(v) => self.ed.route = v,
                    _ => {}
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
                        match c {
                            // Arrowheads only change when the selection is all arrows.
                            Change::Fill(f) if matches!(o.kind, RECT | ELLIPSE) || (o.kind == ARROW && arrows) => o.fill = f,
                            Change::Route(v) if o.kind == ARROW => {
                                o.route = v;
                                links::reroute(o, &|_| None);
                            }
                            _ => {}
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
                    Change::Route(v) => self.ed.route = v,
                    _ => {}
                }
            }
        }
    }

    /// Compact toolbar floating above a multi-selection: how many are selected, align,
    /// distribute and lock. `frame` is the selection's screen frame.
    pub(crate) fn selection_toolbar(&mut self, ui: &mut Ui, frame: Rect, work: Rect, ctx: &Context) {
        let n = self.ed.selected.len();
        let on = n > 1 && self.tool == SELECT && self.ed.idle() && frame.is_positive() && work.intersects(frame);
        let shown = motion::fade(ctx, Id::new("selection-toolbar"), on, 0.14);
        if !on || shown <= 0. {
            return;
        }
        let th = t();
        const B: f32 = 30.;
        let tag = format!("{n} selected");
        let tag_w = measure(ctx, &tag, 12.5, true) + 22.;
        let groups = [3usize, 3, 2, 1];
        let width = 6. + tag_w + groups.iter().map(|g| *g as f32 * B).sum::<f32>() + groups.len() as f32 * 9. + 4.;
        let size = vec2(width, B + 10.);
        // Above the selection, or below it when the top bar is in the way.
        let above = frame.top() - 16. - size.y >= work.top() + 8.;
        let y = if above {
            frame.top() - 16. - size.y
        } else {
            (frame.bottom() + 16.).min(work.bottom() - size.y - 80.)
        };
        let x = (frame.center().x - size.x / 2.).clamp(work.left() + 8., (work.right() - size.x - 8.).max(work.left() + 8.));
        let bar = Rect::from_min_size(pos2(x, y + (1. - shown) * if above { 6. } else { -6. }), size);
        ui.scope(|ui| {
            ui.multiply_opacity(shown);
            let p = ui.painter().clone();
            elevated(&p, bar, 12, th.surface, th.line_soft, 2);
            ui.interact(bar, Id::new("selection-toolbar-bg"), Sense::click_and_drag());
            let mid = bar.center().y;
            let pill = Rect::from_min_size(pos2(bar.left() + 6., mid - 11.), vec2(tag_w - 6., 22.));
            p.rect_filled(pill, 11, th.accent_soft);
            label(&p, pill.center(), Align2::CENTER_CENTER, &tag, 12.5, th.accent, true);
            let mut bx = bar.left() + 6. + tag_w;
            let locked = self.selection_locked();
            let mut run = None;
            let mut i = 0;
            for g in groups {
                p.line_segment([pos2(bx + 4., mid - 9.), pos2(bx + 4., mid + 9.)], (1., th.line_soft));
                bx += 9.;
                for a in &ARRANGE[i..i + g] {
                    let (icon_name, name) = match a.act {
                        Arrange::Lock if locked => ("lock-open", "Unlock"),
                        _ => (a.icon, a.name),
                    };
                    let ready = self.arrange_ready(a.act);
                    let res = Btn::icon(icon_name)
                        .tip(name)
                        .hint(match a.act {
                            Arrange::Spread(_) => "Equal gaps · needs three items",
                            Arrange::Lock if locked => "Lets the selection move again",
                            Arrange::Lock => "Keeps items from moving, resizing or erasing",
                            _ => "",
                        })
                        .key(a.key)
                        .tone(Tone::Ghost)
                        .selected(false)
                        .enabled(ready)
                        .radius(8)
                        .sizes(16., 13.)
                        .id(("arrange", i))
                        .show(ui, Rect::from_min_size(pos2(bx, mid - B / 2.), vec2(B, B)));
                    if res.clicked() {
                        run = Some(a.act);
                    }
                    bx += B;
                    i += 1;
                }
            }
            if let Some(a) = run {
                self.arrange(a);
            }
        });
    }
    /// Small toolbar at a selected link: label and remove.
    pub(crate) fn link_toolbar(&mut self, ui: &mut Ui, at: Pos2, work: Rect, ctx: &Context) {
        let on = self.ed.link.is_some() && self.ed.label.is_none() && self.tool == SELECT && self.ed.idle();
        let shown = motion::fade(ctx, Id::new("link-toolbar"), on, 0.12);
        if !on || shown <= 0. || !work.contains(at) {
            return;
        }
        let th = t();
        let has = self.ed.link.is_some_and(|l| links::label_of(&self.data.items, l).is_some());
        // Compact, so it fits between the two items of a short link.
        const B: f32 = 30.;
        let size = vec2(2. * B + 10., B + 10.);
        let y = if at.y - 24. - size.y > work.top() + 8. { at.y - 24. - size.y } else { at.y + 24. };
        let bar = Rect::from_min_size(pos2(at.x - size.x / 2., y + (1. - shown) * 5.), size);
        ui.scope(|ui| {
            ui.multiply_opacity(shown);
            let p = ui.painter().clone();
            elevated(&p, bar, 12, th.surface, th.line_soft, 2);
            ui.interact(bar, Id::new("link-toolbar-bg"), Sense::click_and_drag());
            let cell = |i: f32| rr(bar.left() + 5. + B * i, bar.top() + 5., B, B);
            if Btn::icon("tag")
                .tone(Tone::Ghost)
                .tip(if has { "Edit label" } else { "Add label" })
                .hint("Or double-click the link")
                .key("Enter")
                .radius(8)
                .sizes(16., 13.)
                .id("link-label")
                .show(ui, cell(0.))
                .clicked()
            {
                self.edit_label();
            }
            if Btn::icon("unlink")
                .tone(Tone::Ghost)
                .tip("Remove link")
                .hint("Ctrl+Z restores it")
                .key("Delete")
                .radius(8)
                .sizes(16., 13.)
                .id("link-remove")
                .show(ui, cell(1.))
                .clicked()
            {
                self.remove_link();
            }
        });
    }
}
enum Mode {
    Pen,
    Shape(usize),
    Text,
    Selection,
}
#[derive(Clone, Copy, PartialEq)]
enum Change {
    None,
    Color(u8),
    Size(u8),
    Marker(bool),
    Fill(u8),
    Route(u8),
}
fn text_center(p: &Painter, at: Pos2, s: &str, size: f32, c: Color32) {
    p.text(at, Align2::CENTER_CENTER, s, FontId::new(size, FontFamily::Name("bold".into())), c);
}
/// A compact panel control with pointer, hover, press and keyboard focus feedback.
/// Returns (clicked, content rect, foreground color).
fn chip(ui: &mut Ui, r: Rect, id: Id, tip: &str, active: bool, swatch: bool) -> (bool, Rect, Color32) {
    let th = t();
    let res = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = motion::fade(ui.ctx(), id.with("hover"), res.hovered(), 0.11);
    let down = motion::fade(ui.ctx(), id.with("down"), res.is_pointer_button_down_on(), 0.07);
    let inner = r.shrink(down * 1.5);
    let p = ui.painter();
    if swatch {
        if active {
            p.circle_stroke(r.center(), 11.5, Stroke::new(2.0_f32, th.accent));
        } else if hover > 0. {
            p.circle_stroke(r.center(), 11.5 - down, Stroke::new(1.5_f32, fade(th.line, hover)));
        }
    } else {
        p.rect_filled(
            inner,
            9,
            if active {
                mix(th.accent, th.accent_hover, hover)
            } else {
                mix(fade(th.tint_hover, hover), th.tint_press, down)
            },
        );
    }
    if res.has_focus() {
        p.rect_stroke(r.expand(1.), 10, Stroke::new(1.5_f32, th.accent), StrokeKind::Outside);
    }
    let clicked = res.clicked();
    if !tip.is_empty() {
        res.on_hover_text(tip);
    }
    (clicked, inner, if active && !swatch { th.accent_ink } else { th.ink })
}
