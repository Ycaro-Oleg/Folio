//! Frames: titled regions that organize a big board (kind `FRAME` in model.rs).
//!
//! A frame is an item like any other (moved, resized, locked, linked, deleted and undone the
//! same way) but it is painted behind everything: a tinted surface, a hairline border and its
//! title above the top-left corner. The title lives in `Item::label`.
//!
//! Membership is computed from geometry, never stored: an item belongs to the smallest frame
//! that fully contains its box (a frame only to a strictly larger frame, so nesting can never
//! form a cycle). Geometry stays the single source of truth, so undo, agent edits, paste,
//! imports and older boards have nothing to keep in sync, and adopting (drop an item in) and
//! releasing (drag it out) follow from the rule. Moving a frame carries everything inside it
//! in the same gesture (one undo step); resizing a frame never scales its members.
use super::*;
use eframe::egui::text::{CCursor, CCursorRange};
use selection::{Gesture, Hit};

/// Size of a frame made with a click or from the palette.
pub(crate) const DEFAULT: Vec2 = vec2(640., 420.);
/// Smallest frame a resize leaves.
pub(crate) const MIN: Vec2 = vec2(120., 80.);
/// Room around the selection when Ctrl+Alt+F wraps it in a frame.
pub(crate) const PADDING: f32 = 48.;

/// Frame state kept between frames (not saved).
#[derive(Default)]
pub(crate) struct State {
    /// Title boxes in board units from the last paint, for picking.
    pub(crate) titles: Vec<(u64, Rect)>,
}

fn area(r: Rect) -> f32 {
    r.width() * r.height()
}
/// Title font size at zoom `z`: follows the board, clamped so it stays readable.
pub(crate) fn title_size(z: f32) -> f32 {
    (14. * z).clamp(12., 17.)
}
/// The frame holding box `r` of item `id`: the smallest frame fully containing it. A frame
/// (`frame`) only sits in a strictly larger frame; ties go to the later frame.
fn holder(items: &[Item], id: u64, r: Rect, frame: bool, skip: &dyn Fn(u64) -> bool) -> Option<u64> {
    let mut best: Option<(f32, u64)> = None;
    for f in items.iter().filter(|f| f.kind == FRAME && f.id != id && !skip(f.id)) {
        let fr = f.rect();
        let a = area(fr);
        if !fr.contains_rect(r) || (frame && a <= area(r)) {
            continue;
        }
        if best.is_none_or(|(b, _)| a <= b) {
            best = Some((a, f.id));
        }
    }
    best.map(|b| b.1)
}
/// Item → the frame it belongs to, for every item inside a frame.
pub(crate) fn owners(items: &[Item]) -> HashMap<u64, u64> {
    if !items.iter().any(|o| o.kind == FRAME) {
        return HashMap::new();
    }
    items
        .iter()
        .filter_map(|o| holder(items, o.id, o.rect(), o.kind == FRAME, &|_| false).map(|f| (o.id, f)))
        .collect()
}
/// Everything inside the frames `roots`, nested frames and their contents included.
pub(crate) fn descendants(items: &[Item], roots: &[u64]) -> Vec<u64> {
    if roots.is_empty() {
        return vec![];
    }
    let own = owners(items);
    items
        .iter()
        .filter(|o| !roots.contains(&o.id))
        .filter(|o| {
            let mut at = o.id;
            for _ in 0..64 {
                match own.get(&at) {
                    Some(f) if roots.contains(f) => return true,
                    Some(f) => at = *f,
                    None => return false,
                }
            }
            false
        })
        .map(|o| o.id)
        .collect()
}
/// Adds the contents of the frames being moved to a move's start positions.
pub(crate) fn carry(items: &[Item], start: &mut Vec<(u64, f32, f32)>) {
    let roots: Vec<u64> = start
        .iter()
        .filter(|s| items.iter().any(|o| o.id == s.0 && o.kind == FRAME))
        .map(|s| s.0)
        .collect();
    for id in descendants(items, &roots) {
        if !start.iter().any(|s| s.0 == id) {
            if let Some(o) = items.iter().find(|o| o.id == id) {
                start.push((id, o.x, o.y));
            }
        }
    }
}
/// Positions of the selected frames and their contents before an arrange command moves them.
pub(crate) fn before_arrange(items: &[Item], ids: &[u64]) -> Vec<(u64, Pos2, Vec<u64>)> {
    items
        .iter()
        .filter(|o| o.kind == FRAME && ids.contains(&o.id))
        .map(|o| {
            let inside = descendants(items, &[o.id]).into_iter().filter(|m| !ids.contains(m)).collect();
            (o.id, pos2(o.x, o.y), inside)
        })
        .collect()
}
/// Moves the contents of frames an arrange command moved by the same offset.
pub(crate) fn after_arrange(items: &mut [Item], moved: Vec<(u64, Pos2, Vec<u64>)>) {
    for (id, was, inside) in moved {
        let Some(d) = items.iter().find(|o| o.id == id).map(|o| pos2(o.x, o.y) - was) else { continue };
        if d == Vec2::ZERO {
            continue;
        }
        for o in items.iter_mut().filter(|o| inside.contains(&o.id)) {
            o.x += d.x;
            o.y += d.y;
        }
    }
}
/// Picks frames at `p`, innermost first: on the border (within `tol`) is a solid hit, inside
/// is a soft one (a click there is paper; a drag moves the frame only when it is selected).
pub(crate) fn hit(items: &[Item], p: Pos2, tol: f32) -> Option<Hit> {
    let (mut hard, mut soft): (Option<(f32, u64)>, Option<(f32, u64)>) = (None, None);
    for f in items.iter().filter(|f| f.kind == FRAME) {
        let r = f.rect();
        if !r.expand(tol).contains(p) {
            continue;
        }
        let slot = if r.shrink(tol).contains(p) { &mut soft } else { &mut hard };
        let a = area(r);
        if slot.is_none_or(|(b, _)| a <= b) {
            *slot = Some((a, f.id));
        }
    }
    hard.map(|h| Hit { id: h.1, soft: false }).or(soft.map(|s| Hit { id: s.1, soft: true }))
}
/// Frame an arrow end at `p` attaches to: one whose border is within `tol` (inside a frame,
/// arrow ends stay free so they can join items there).
pub(crate) fn bind_target(items: &[Item], p: Pos2, skip: u64, tol: f32) -> Option<u64> {
    hit(items, p, tol).filter(|h| !h.soft && h.id != skip).map(|h| h.id)
}
/// Next free default name: "Frame 1", "Frame 2"…
pub(crate) fn next_name(items: &[Item]) -> String {
    let n = items
        .iter()
        .filter(|o| o.kind == FRAME)
        .filter_map(|o| o.label.strip_prefix("Frame ")?.trim().parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("Frame {}", n + 1)
}
/// Sorts `v` in reading order: rows top to bottom (a box joins a row when its top is above the
/// middle of the row's first box), then left to right.
pub(crate) fn reading_order<T>(v: Vec<T>, rect: impl Fn(&T) -> Rect) -> Vec<T> {
    let mut v = v;
    v.sort_by(|a, b| rect(a).top().total_cmp(&rect(b).top()));
    let mut rows: Vec<Vec<T>> = vec![];
    for x in v {
        let r = rect(&x);
        match rows.last_mut() {
            Some(row) if r.top() < rect(&row[0]).center().y => row.push(x),
            _ => rows.push(vec![x]),
        }
    }
    rows.into_iter()
        .flat_map(|mut row| {
            row.sort_by(|a, b| rect(a).left().total_cmp(&rect(b).left()));
            row
        })
        .collect()
}
/// Offset for copies that include a frame: beside the originals instead of overlapping them.
pub(crate) fn beside(items: &[Item]) -> Option<Vec2> {
    items
        .iter()
        .any(|o| o.kind == FRAME)
        .then(|| vec2(items.iter().fold(Rect::NOTHING, |b, o| b.union(o.rect())).width() + 60., 0.))
}

impl App {
    fn is_frame(&self, id: u64) -> bool {
        self.data.items.iter().any(|o| o.id == id && o.kind == FRAME)
    }
    /// What is under board point `p`: an item, else a frame title, else a frame.
    pub(crate) fn pick_at(&self, p: Pos2, tol: f32) -> Option<Hit> {
        let h = selection::hit(&self.data.items, p, tol);
        if h.is_some_and(|h| !self.is_frame(h.id)) {
            return h;
        }
        if let Some(&(id, _)) = self.ed.frame.titles.iter().rev().find(|(_, r)| r.contains(p)) {
            return Some(Hit { id, soft: false });
        }
        h
    }
    /// Like `pick_at`, but the empty inside of a frame counts as paper.
    pub(crate) fn pick_solid(&self, p: Pos2, tol: f32) -> Option<Hit> {
        self.pick_at(p, tol).filter(|h| !(h.soft && self.is_frame(h.id)))
    }
    /// Frames in reading order.
    pub(crate) fn frames_in_order(&self) -> Vec<(u64, String)> {
        let list: Vec<&Item> = self.data.items.iter().filter(|o| o.kind == FRAME).collect();
        reading_order(list, |o| o.rect()).into_iter().map(|o| (o.id, frame_name(o))).collect()
    }
    fn push_frame(&mut self, r: Rect) -> u64 {
        let mut o = Item::new(self.data.next, FRAME, r.min.x, r.min.y, self.data.folder.clone());
        o.w = r.width().max(MIN.x);
        o.h = r.height().max(MIN.y);
        o.label = next_name(&self.data.items);
        self.data.next += 1;
        let id = o.id;
        // At the back of the list, so exports and agents that read in order see it first.
        self.data.items.insert(0, o);
        self.ed.selected = vec![id];
        self.ed.link = None;
        self.focus = None;
        self.dirty = true;
        id
    }
    /// The Frame tool: a drag frames that area, a click places a default frame.
    pub(crate) fn create_frame(&mut self, from: Pos2, to: Pos2, z: f32) {
        let r = Rect::from_two_pos(from, to);
        let r = if r.width() * z < 8. && r.height() * z < 8. { Rect::from_center_size(from, DEFAULT) } else { r };
        self.push_frame(r);
        self.tool = tools::SELECT;
    }
    /// A default frame in the middle of the view (palette "New frame").
    pub(crate) fn new_frame(&mut self) {
        self.end_edit();
        let c = (-self.pan / self.z).to_pos2();
        self.push_frame(Rect::from_center_size(c, DEFAULT));
        self.notice = "Frame added · Enter renames".into();
    }
    /// Wraps the selection in a frame with room around it (Ctrl+Alt+F).
    pub(crate) fn frame_selection(&mut self) {
        let ids = self.ed.selected.clone();
        let b = selection::bounds(&self.data.items, &ids);
        if ids.is_empty() || !b.is_finite() || b.is_negative() {
            self.notice = "Select items to frame · or press F to draw a frame".into();
            return;
        }
        self.end_edit();
        let r = b.expand(PADDING);
        self.push_frame(Rect::from_center_size(r.center(), r.size().max(MIN)));
        let n = ids.len();
        self.notice = format!("Framed {n} item{} · Enter renames", if n == 1 { "" } else { "s" });
    }
    /// Glides to frame `id` and selects it.
    pub(crate) fn go_frame(&mut self, id: u64, r: Rect) {
        let Some(b) = self.data.items.iter().find(|o| o.id == id && o.kind == FRAME).map(|o| o.rect()) else {
            return;
        };
        self.end_edit();
        // Room for the title above the frame.
        let b = Rect::from_min_max(b.min - vec2(0., 30.), b.max);
        self.ed.goal = Some(self.framing(r, b, 1.25));
        self.ed.selected = vec![id];
        self.ed.link = None;
        self.focus = None;
    }
    /// Shift+F: the frame after the selected one (or the one holding the selection).
    pub(crate) fn next_frame(&mut self, r: Rect) {
        let list = self.frames_in_order();
        if list.is_empty() {
            self.notice = "No frames yet · press F to draw one".into();
            return;
        }
        let own = owners(&self.data.items);
        let current = match self.ed.selected.first() {
            Some(&id) if self.is_frame(id) => Some(id),
            Some(id) => own.get(id).copied(),
            None => None,
        };
        let at = current.and_then(|c| list.iter().position(|f| f.0 == c));
        let next = at.map_or(0, |i| (i + 1) % list.len());
        self.go_frame(list[next].0, r);
    }
    /// The frame a moving selection would land in, for the drop highlight.
    fn drop_target(&self) -> Option<u64> {
        let Gesture::Move { start, .. } = &self.ed.gesture else { return None };
        let moving = |id: u64| start.iter().any(|s| s.0 == id);
        let mut b = Rect::NOTHING;
        let mut frame = false;
        for o in self.data.items.iter().filter(|o| moving(o.id)) {
            b = b.union(o.rect());
            frame |= o.kind == FRAME;
        }
        if !b.is_positive() {
            return None;
        }
        holder(&self.data.items, u64::MAX, b, frame, &moving)
    }
    /// Paints every frame behind the links and items (largest first, so nested frames show):
    /// tinted surface, hairline border and the title above the top-left corner. Records title
    /// boxes for picking.
    pub(crate) fn paint_frames(&mut self, p: &Painter, origin: Pos2, work: Rect, hover: Option<u64>) {
        self.ed.frame.titles.clear();
        if !self.data.items.iter().any(|o| o.kind == FRAME) {
            return;
        }
        let th = t();
        let z = self.z;
        let ctx = p.ctx().clone();
        let drop = self.drop_target();
        let size = title_size(z);
        let mut list: Vec<&Item> = self.data.items.iter().filter(|o| o.kind == FRAME).collect();
        list.sort_by(|a, b| area(b.rect()).total_cmp(&area(a.rect())));
        let mut titles = vec![];
        for o in list {
            let sr = Rect::from_min_size(origin + o.rect().min.to_vec2() * z, o.rect().size() * z);
            let selected = self.ed.is(o.id);
            let target = drop == Some(o.id);
            let color = if selected || target {
                th.accent
            } else if hover == Some(o.id) {
                th.ink
            } else {
                th.muted
            };
            let shown = chrome::fit_text(&ctx, &frame_name(o), size, true, (sr.width() - 4.).max(48.));
            let g = ctx.fonts(|f| f.layout_no_wrap(shown, font(size, true), color));
            let tr = Rect::from_min_size(pos2(sr.left() + 1., sr.top() - 5. - g.size().y), g.size());
            let board = Rect::from_min_max(((tr.min - origin) / z).to_pos2(), ((tr.max - origin) / z).to_pos2());
            titles.push((o.id, board.expand(3. / z)));
            if !work.intersects(sr.union(tr)) {
                continue;
            }
            let rad = (8. * z).clamp(2., 10.) as u8;
            let fill = if target { mix(fade(th.surface, 0.7), fade(th.accent_soft, 0.8), 0.5) } else { fade(th.surface, 0.62) };
            let edge = if target { Stroke::new(1.6_f32, th.accent) } else { Stroke::new(1.0_f32, th.line) };
            p.rect(sr, rad, fill, edge, StrokeKind::Inside);
            if self.ed.editing != Some(o.id) {
                p.galley(tr.min, g, color);
            }
        }
        self.ed.frame.titles = titles;
    }
    /// The title field while a frame is renamed, and frames as Link tool targets. Registered
    /// above the paper so they get the pointer there; items registered later stay on top.
    /// Returns the frame chosen with the Link tool and whether renaming finished.
    pub(crate) fn frame_widgets(&mut self, ui: &mut Ui, origin: Pos2, work: Rect, tool: usize, focus: bool) -> (Option<u64>, bool) {
        let th = t();
        let z = self.z;
        let mut link = None;
        let cp = ui.painter().with_clip_rect(work);
        if tool == tools::LINK {
            let frames: Vec<(u64, Rect)> = self
                .data
                .items
                .iter()
                .filter(|o| o.kind == FRAME)
                .map(|o| (o.id, Rect::from_min_size(origin + o.rect().min.to_vec2() * z, o.rect().size() * z)))
                .collect();
            for (id, sr) in frames {
                let area = sr.intersect(work);
                if !area.is_positive() {
                    continue;
                }
                let choice = ui.interact(area, Id::new(("link", id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if choice.hovered() {
                    cp.rect_stroke(sr.expand(4.), 6, (2., th.accent), StrokeKind::Outside);
                }
                if choice.clicked() {
                    link = Some(id);
                }
            }
        }
        let mut done = false;
        let editing = self.ed.editing.filter(|id| self.is_frame(*id));
        if let Some(o) = editing.and_then(|id| self.data.items.iter_mut().find(|o| o.id == id)) {
            let sr = Rect::from_min_size(origin + o.rect().min.to_vec2() * z, o.rect().size() * z);
            let size = title_size(z);
            let h = size * 1.4 + 8.;
            let field = Rect::from_min_size(pos2(sr.left() - 4., sr.top() - 2. - h), vec2(sr.width().clamp(160., 420.), h));
            ui.painter().rect(field, 6, th.surface, Stroke::new(1.5_f32, th.accent), StrokeKind::Outside);
            let res = ui.put(
                field,
                TextEdit::singleline(&mut o.label)
                    .id(Id::new(("frame-title", o.id)))
                    .font(font(size, true))
                    .text_color(th.ink)
                    .frame(false)
                    .char_limit(80)
                    .margin(Margin::symmetric(4, 3)),
            );
            ux::text_stop(ui, &res);
            if focus {
                res.request_focus();
                if let Some(mut s) = TextEdit::load_state(ui.ctx(), res.id) {
                    let n = o.label.chars().count();
                    s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
                    s.store(ui.ctx(), res.id);
                }
            }
            if res.lost_focus() || (!focus && !res.has_focus() && !res.gained_focus()) {
                let trimmed = o.label.trim().to_string();
                o.label = trimmed;
                done = true;
            }
        }
        (link, done)
    }
    /// Notice after deleting `gone` when it is a single frame: its contents stay.
    pub(crate) fn frame_delete_notice(&self, gone: &[u64]) -> Option<String> {
        let [id] = gone else { return None };
        if !self.is_frame(*id) {
            return None;
        }
        let n = descendants(&self.data.items, &[*id]).len();
        Some(match n {
            0 => "Removed frame · Ctrl+Z restores".into(),
            1 => "Removed frame · its item stays · Ctrl+Z restores".into(),
            n => format!("Removed frame · its {n} items stay · Ctrl+Z restores"),
        })
    }
}
/// A frame's shown name: its title, or "Frame" when it has none.
pub(crate) fn frame_name(o: &Item) -> String {
    let s = o.label.trim();
    if s.is_empty() { "Frame".into() } else { s.into() }
}
/// Preview of a frame being dragged out with the Frame tool (screen rect `sr`).
pub(crate) fn preview(p: &Painter, sr: Rect, z: f32) {
    let th = t();
    let rad = (8. * z).clamp(2., 10.) as u8;
    p.rect(sr, rad, fade(th.surface, 0.62), Stroke::new(1.2_f32, th.accent), StrokeKind::Inside);
}

impl App {
    /// Capture scene for `frames` and `find`: a board organized into three titled frames with
    /// notes, shapes and an agent terminal inside, the middle frame selected.
    pub(crate) fn frames_scene(&mut self) {
        // A sample project folder, so captures never show where Folio runs from.
        self.data.folder = "C:/Projects/checkout-flow".into();
        let folder = self.data.folder.clone();
        self.data.library.hidden = true;
        self.data.library.project = "Checkout flow".into();
        self.data.links.clear();
        let item = |id: u64, k: usize, x: f32, y: f32, w: f32, h: f32, body: &str| {
            let mut o = Item::new(id, k, x, y, folder.clone());
            (o.w, o.h) = (w, h);
            o.body = body.into();
            o
        };
        let frame = |id: u64, x: f32, y: f32, w: f32, h: f32, title: &str| {
            let mut o = item(id, FRAME, x, y, w, h, "");
            o.label = title.into();
            o
        };
        let shape = |id: u64, k: usize, x: f32, y: f32, w: f32, h: f32, body: &str, color: u8| {
            let mut o = item(id, k, x, y, w, h, body);
            o.pen = Pen { color, size: 1, marker: false };
            o.fill = 1;
            o
        };
        let mut items = vec![
            frame(1, -800., -290., 420., 560., "Research"),
            frame(2, -330., -290., 560., 560., "Build"),
            frame(3, 280., -290., 440., 560., "Review"),
            item(4, NOTE, -770., -240., 360., 170., "Shoppers drop off at shipping. Keep the cart summary visible while paying."),
            item(5, NOTE, -770., -40., 360., 150., "Checkout benchmark: three steps, one screen on desktop."),
            item(6, TEXT, -770., 160., 300., 40., "Sources: 12 interviews"),
        ];
        let mut agent = item(7, 0, -300., -240., 500., 330., "");
        agent.label = "Checkout agent".into();
        items.push(agent);
        items.push(shape(8, RECT, -300., 130., 150., 86., "Cart", 4));
        items.push(shape(9, RECT, 30., 130., 150., 86., "Payment", 4));
        items.push(shape(10, RECT, 310., -240., 380., 120., "Accessibility pass", 2));
        let mut ship = shape(11, ELLIPSE, 400., 20., 200., 120., "Ship", 3);
        ship.fill = 2;
        items.push(ship);
        items.push(item(12, TEXT, 310., 190., 380., 40., "Checkout review on Friday"));
        let bind = |to: u64| Some(Bind { to, at: [0.5, 0.5], precise: false });
        for (id, a, b) in [(13, 8, 9), (14, 10, 11)] {
            let mut o = Item::new(id, ARROW, 0., 0., String::new());
            o.pen = Pen { color: 0, size: 1, marker: false };
            o.binds = [bind(a), bind(b)];
            o.set_ends(pos2(0., 0.), pos2(100., 0.));
            items.push(o);
        }
        self.data.items = items;
        self.data.links = vec![(4, 7), (5, 7)];
        links::settle(&mut self.data.items);
        self.data.next = 15;
        self.ed.selected = vec![2];
    }
}
