//! Editor state for the board: selection, the active pointer gesture, styles, the view
//! animation and pure geometry helpers (hit-testing, marquee and alignment snapping).
use super::*;

/// Pick distance in screen points for thin geometry (arrows, ink, outlines).
pub(crate) const PICK: f32 = 7.;
/// Snap distance in screen points.
pub(crate) const SNAP: f32 = 6.;
/// Grid spacing in board units; matches the dot grid.
pub(crate) const GRID: f32 = 23.;

#[derive(Clone, Default)]
pub(crate) enum Gesture {
    #[default]
    Idle,
    /// Rubber-band selection; `base` is kept when Shift adds to the selection.
    Marquee { from: Pos2, to: Pos2, base: Vec<u64> },
    /// Moving the selection; positions at the start so snapping never drifts. `binds` keeps
    /// the arrows' bindings so Escape can restore ends that moving detached.
    Move { from: Pos2, start: Vec<(u64, f32, f32)>, binds: Vec<(u64, [Option<Bind>; 2])> },
    Resize { id: u64, handle: usize, from: Pos2, orig: Item },
    /// Scaling a multi-selection from a handle of its group frame (board units).
    GroupResize { handle: usize, from: Pos2, frame: Rect, orig: Vec<Item> },
    /// Dragging one end of an arrow; it binds to the item it is dropped on.
    Endpoint { id: u64, end: usize, orig: Item },
    /// A stroke in progress, in sheet coordinates (`sheet`) or board coordinates.
    Draw { sheet: Option<u64>, pts: Vec<[f32; 2]>, pen: Pen },
    Erase { last: Pos2 },
    /// Rectangle, ellipse or arrow being dragged out; arrows bind their ends like endpoints.
    Create { kind: usize, from: Pos2, to: Pos2, binds: [Option<Bind>; 2] },
    Pan,
}
/// Ways to line up a selection.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}
/// A thin alignment guide between two board points.
pub(crate) type Guide = [Pos2; 2];

/// Animated camera move from one view to another.
#[derive(Clone, Copy)]
pub(crate) struct Glide {
    from: (Vec2, f32),
    to: (Vec2, f32),
    start: f64,
}
pub(crate) const GLIDE: f64 = 0.22;

pub(crate) struct Editor {
    pub(crate) selected: Vec<u64>,
    pub(crate) hover: Option<u64>,
    pub(crate) gesture: Gesture,
    pub(crate) history: history::History,
    /// Current pen and highlighter style.
    pub(crate) pen: Pen,
    /// Current outline style and fill for new shapes.
    pub(crate) shape_pen: Pen,
    pub(crate) fill: u8,
    /// Arrowheads for new arrows (see `Item::fill`).
    pub(crate) arrow: u8,
    /// Route of new arrows: 0 straight, 1 curved.
    pub(crate) route: u8,
    /// Current text style.
    pub(crate) text_pen: Pen,
    /// Last used shape tool, shown on the dock.
    pub(crate) shape: usize,
    /// Text item or shape label being edited, and whether its field still needs focus.
    pub(crate) editing: Option<u64>,
    pub(crate) focus_edit: bool,
    pub(crate) guides: Vec<Guide>,
    pub(crate) grid: bool,
    /// Strokes (item, index) the eraser will remove; `usize::MAX` means the whole item.
    pub(crate) erasing: Vec<(u64, usize)>,
    pub(crate) trail: Vec<(Pos2, f64)>,
    /// Last ink drawing and when it was drawn, so quick strokes join one drawing.
    pub(crate) last_ink: Option<(u64, f64)>,
    /// Internal clipboard (also mirrored to the system clipboard as text).
    pub(crate) clip: Option<(Vec<Item>, Vec<(u64, u64)>)>,
    pub(crate) pastes: u32,
    /// Requested camera target (set by `fit`), the running glide and the last view we set.
    pub(crate) goal: Option<(Vec2, f32)>,
    pub(crate) glide: Option<Glide>,
    pub(crate) view: Option<(Vec2, f32)>,
    /// Time of the last keyboard event, to coalesce typing and nudges into one undo step.
    pub(crate) last_key: f64,
    pub(crate) middle: bool,
    /// The selected Folio link, and the one under the pointer.
    pub(crate) link: Option<(u64, u64)>,
    pub(crate) hover_link: Option<(u64, u64)>,
    /// Link label being edited: the link, its text and whether the field still needs focus.
    pub(crate) label: Option<((u64, u64), String, bool)>,
    /// Item an arrow end being dragged would attach to, and its precise anchor if any.
    pub(crate) bind_hint: Option<(u64, Option<Pos2>)>,
    /// Frame titles, the title being edited and the frame a drag would drop into (frame.rs).
    pub(crate) frame: frame::State,
    /// The find bar (find.rs).
    pub(crate) find: find::Find,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            selected: vec![],
            hover: None,
            gesture: Gesture::Idle,
            history: Default::default(),
            pen: Pen::default(),
            shape_pen: Pen::default(),
            fill: 0,
            arrow: 0,
            route: 0,
            text_pen: Pen::default(),
            shape: RECT,
            editing: None,
            focus_edit: false,
            guides: vec![],
            grid: false,
            erasing: vec![],
            trail: vec![],
            last_ink: None,
            clip: None,
            pastes: 0,
            goal: None,
            glide: None,
            view: None,
            last_key: f64::NEG_INFINITY,
            middle: false,
            link: None,
            hover_link: None,
            label: None,
            bind_hint: None,
            frame: Default::default(),
            find: Default::default(),
        }
    }
}
impl Editor {
    pub(crate) fn is(&self, id: u64) -> bool {
        self.selected.contains(&id)
    }
    pub(crate) fn select(&mut self, id: u64, add: bool) {
        if !add {
            self.selected.clear();
        }
        if !self.selected.contains(&id) {
            self.selected.push(id);
        }
    }
    pub(crate) fn toggle(&mut self, id: u64) {
        if let Some(i) = self.selected.iter().position(|v| *v == id) {
            self.selected.remove(i);
        } else {
            self.selected.push(id);
        }
    }
    pub(crate) fn idle(&self) -> bool {
        matches!(self.gesture, Gesture::Idle)
    }
    /// Advance the camera glide. Returns true while animating. With `calm` (reduced motion)
    /// the camera jumps straight to its goal.
    pub(crate) fn step(&mut self, pan: &mut Vec2, z: &mut f32, now: f64, calm: bool) -> bool {
        if self.view.is_some_and(|(p, s)| p != *pan || s != *z) {
            // Something else moved the camera (zoom buttons, sidebar jump): stop gliding.
            self.glide = None;
        }
        if let Some(goal) = self.goal.take() {
            self.glide = Some(Glide {
                from: (*pan, *z),
                to: goal,
                start: now,
            });
        }
        if calm {
            if let Some(g) = self.glide.take() {
                (*pan, *z) = g.to;
            }
            self.view = Some((*pan, *z));
            return false;
        }
        let Some(g) = self.glide else {
            self.view = Some((*pan, *z));
            return false;
        };
        let t = ((now - g.start) / GLIDE).clamp(0., 1.) as f32;
        let e = 1. - (1. - t).powi(3);
        // Interpolate the board point at the view center and the zoom in log space.
        let (c0, c1) = (-g.from.0 / g.from.1, -g.to.0 / g.to.1);
        let lz = g.from.1.ln() + (g.to.1.ln() - g.from.1.ln()) * e;
        *z = lz.exp();
        *pan = -(c0 + (c1 - c0) * e) * *z;
        if t >= 1. {
            *pan = g.to.0;
            *z = g.to.1;
            self.glide = None;
        }
        self.view = Some((*pan, *z));
        self.glide.is_some()
    }
}

/// Result of picking at a point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Hit {
    pub(crate) id: u64,
    /// Inside an unfilled shape rather than on its outline: a click selects it, a drag
    /// starts a marquee unless it is already selected.
    pub(crate) soft: bool,
}
fn ellipse_d(r: Rect, p: Pos2) -> f32 {
    let c = r.center();
    let (a, b) = (r.width() * 0.5, r.height() * 0.5);
    if a <= 0. || b <= 0. {
        return f32::MAX;
    }
    let d = vec2((p.x - c.x) / a, (p.y - c.y) / b).length();
    // Approximate distance from the outline in board units.
    (d - 1.) * a.min(b)
}
/// Topmost item at `p` (board units). `tol` is the pick distance in board units. Frames sit
/// behind everything: they are tried last, innermost first, and only their border is solid
/// (inside a frame is a soft hit). Frame titles are picked by `App::pick_at` (frame.rs).
pub(crate) fn hit(items: &[Item], p: Pos2, tol: f32) -> Option<Hit> {
    for o in items.iter().rev() {
        if o.kind == FRAME {
            continue;
        }
        let r = o.rect();
        if !r.expand(tol + 30.).contains(p) {
            continue;
        }
        let edge = tol + shapes::outline_width(o.pen) * 0.5;
        let found = match o.kind {
            RECT => {
                let inside = r.contains(p);
                let d = if inside {
                    (p.x - r.left())
                        .min(r.right() - p.x)
                        .min(p.y - r.top())
                        .min(r.bottom() - p.y)
                } else {
                    r.distance_to_pos(p)
                };
                if d <= edge {
                    Some(false)
                } else if inside {
                    Some(o.fill == 0)
                } else {
                    None
                }
            }
            ELLIPSE => {
                let d = ellipse_d(r, p);
                if d.abs() <= edge {
                    Some(false)
                } else if d < 0. {
                    Some(o.fill == 0)
                } else {
                    None
                }
            }
            ARROW | DRAWING => {
                let local = p - o.rect().min.to_vec2();
                o.lines
                    .iter()
                    .enumerate()
                    .any(|(i, l)| ink::touches(l, local, local, tol + ink::radius(o.stroke_pen(i))))
                    .then_some(false)
            }
            _ => r.contains(p).then_some(false),
        };
        if let Some(soft) = found {
            return Some(Hit { id: o.id, soft });
        }
    }
    frame::hit(items, p, tol)
}
/// Items touched by a marquee (board units). Hollow shapes need the marquee to reach
/// their outline or contain them; strokes need the marquee to cross the ink.
pub(crate) fn brush(items: &[Item], m: Rect) -> Vec<u64> {
    items
        .iter()
        .filter(|o| {
            let r = o.rect();
            if !m.intersects(r) {
                return false;
            }
            if m.contains_rect(r) {
                return true;
            }
            match o.kind {
                ARROW | DRAWING => {
                    let at = r.min.to_vec2();
                    let corners = [m.left_top(), m.right_top(), m.right_bottom(), m.left_bottom()];
                    o.lines.iter().any(|l| {
                        l.iter().any(|p| m.contains(Pos2::from(*p) + at))
                            || l.windows(2).any(|w| {
                                (0..4).any(|k| {
                                    ink::segment_distance(
                                        Pos2::from(w[0]) + at,
                                        Pos2::from(w[1]) + at,
                                        corners[k],
                                        corners[(k + 1) % 4],
                                    ) == 0.
                                })
                            })
                    })
                }
                RECT | ELLIPSE if o.fill == 0 => {
                    let inner = r.shrink(shapes::outline_width(o.pen) + 2.);
                    !inner.contains_rect(m)
                }
                // A marquee inside a frame selects what it touches, never the frame itself.
                FRAME => false,
                _ => true,
            }
        })
        .map(|o| o.id)
        .collect()
}
/// Union of the given items' rects.
pub(crate) fn bounds(items: &[Item], ids: &[u64]) -> Rect {
    items
        .iter()
        .filter(|o| ids.contains(&o.id))
        .fold(Rect::NOTHING, |b, o| b.union(o.rect()))
}
/// Snap a moving rect to the edges and centers of `others`. Returns the offset to add
/// and guides for every alignment that holds after snapping.
pub(crate) fn snap(moving: Rect, others: &[Rect], tol: f32) -> (Vec2, Vec<Guide>) {
    let xs = |r: Rect| [r.left(), r.center().x, r.right()];
    let ys = |r: Rect| [r.top(), r.center().y, r.bottom()];
    let best = |mine: [f32; 3], theirs: &dyn Fn(Rect) -> [f32; 3]| {
        let mut best: Option<f32> = None;
        for o in others {
            for t in theirs(*o) {
                for m in mine {
                    let d = t - m;
                    if d.abs() <= tol && best.is_none_or(|b| d.abs() < b.abs()) {
                        best = Some(d);
                    }
                }
            }
        }
        best.unwrap_or(0.)
    };
    let off = vec2(best(xs(moving), &xs), best(ys(moving), &ys));
    let r = moving.translate(off);
    let mut guides = vec![];
    for o in others {
        for m in xs(r) {
            if xs(*o).iter().any(|t| (t - m).abs() < 0.01) {
                guides.push([pos2(m, r.top().min(o.top())), pos2(m, r.bottom().max(o.bottom()))]);
            }
        }
        for m in ys(r) {
            if ys(*o).iter().any(|t| (t - m).abs() < 0.01) {
                guides.push([pos2(r.left().min(o.left()), m), pos2(r.right().max(o.right()), m)]);
            }
        }
    }
    (off, guides)
}
/// Round a board position to the grid.
pub(crate) fn to_grid(v: f32) -> f32 {
    (v / GRID).round() * GRID
}
/// Smallest size an item can be resized to (board units).
pub(crate) fn min_size(o: &Item) -> Vec2 {
    match o.kind {
        k if k < SKETCH => vec2(380., 204.),
        RECT | ELLIPSE => vec2(12., 12.),
        DRAWING => vec2(2. * PAD + 4., 2. * PAD + 4.),
        FRAME => frame::MIN,
        _ => vec2(214., 150.),
    }
}
/// An arrow with an end attached to an item: it follows that item instead of moving itself.
pub(crate) fn follows(o: &Item) -> bool {
    o.kind == ARROW && o.binds.iter().any(Option::is_some)
}
/// Items an arrange command moves: selected, unlocked, and not arrows that follow items.
fn movable(o: &Item, ids: &[u64]) -> bool {
    ids.contains(&o.id) && !o.locked && !follows(o)
}
/// Line up the selection on one edge or center of its bounds. Locked items stay put but
/// still count toward the bounds. Returns true when anything moved.
pub(crate) fn align(items: &mut [Item], ids: &[u64], how: Align) -> bool {
    let b = items
        .iter()
        .filter(|o| ids.contains(&o.id) && !follows(o))
        .fold(Rect::NOTHING, |b, o| b.union(o.rect()));
    if b.min.x > b.max.x {
        return false;
    }
    let mut moved = false;
    for o in items.iter_mut().filter(|o| movable(o, ids)) {
        let r = o.rect();
        let d = match how {
            Align::Left => vec2(b.left() - r.left(), 0.),
            Align::Center => vec2(b.center().x - r.center().x, 0.),
            Align::Right => vec2(b.right() - r.right(), 0.),
            Align::Top => vec2(0., b.top() - r.top()),
            Align::Middle => vec2(0., b.center().y - r.center().y),
            Align::Bottom => vec2(0., b.bottom() - r.bottom()),
        };
        if d.length() > 1e-3 {
            o.x += d.x;
            o.y += d.y;
            moved = true;
        }
    }
    moved
}
/// Spread three or more items so the gaps between them are equal, keeping the first and last
/// in place. Items that overlap too much for gaps are spread by their centers instead.
pub(crate) fn distribute(items: &mut [Item], ids: &[u64], horizontal: bool) -> bool {
    let span = |r: Rect| if horizontal { (r.left(), r.width()) } else { (r.top(), r.height()) };
    let mut list: Vec<(usize, f32, f32)> = items
        .iter()
        .enumerate()
        .filter(|(_, o)| movable(o, ids))
        .map(|(i, o)| {
            let (start, size) = span(o.rect());
            (i, start, size)
        })
        .collect();
    let n = list.len();
    if n < 3 {
        return false;
    }
    list.sort_by(|a, b| (a.1 + a.2 * 0.5).total_cmp(&(b.1 + b.2 * 0.5)));
    let (first, last) = (list[0], list[n - 1]);
    let total = last.1 + last.2 - first.1;
    let gap = (total - list.iter().map(|l| l.2).sum::<f32>()) / (n - 1) as f32;
    let mut at = first.1;
    let mut moved = false;
    for (k, &(i, start, size)) in list.iter().enumerate() {
        let goal = if gap >= 0. {
            let g = at;
            at += size + gap;
            g
        } else {
            let (c0, c1) = (first.1 + first.2 * 0.5, last.1 + last.2 * 0.5);
            c0 + (c1 - c0) * k as f32 / (n - 1) as f32 - size * 0.5
        };
        let d = goal - start;
        if d.abs() > 1e-3 {
            if horizontal {
                items[i].x += d;
            } else {
                items[i].y += d;
            }
            moved = true;
        }
    }
    moved
}
/// Place `o` (a copy of `orig`) where `orig` lands when its group frame `from` is scaled to
/// `to`. Shapes, ink, cards and arrows scale; text keeps its size and moves with its center;
/// cards never shrink below their minimum and images keep their proportions.
pub(crate) fn scale_into(o: &mut Item, orig: &Item, from: Rect, to: Rect) {
    let s = vec2(to.width() / from.width().max(1e-3), to.height() / from.height().max(1e-3));
    let map = |p: Pos2| to.min + (p - from.min) * s;
    match orig.kind {
        ARROW => {
            let pts: Vec<Pos2> = orig.path().into_iter().map(map).collect();
            o.set_path(&pts);
        }
        TEXT => {
            let c = map(orig.rect().center());
            o.x = c.x - orig.w * 0.5;
            o.y = c.y - orig.h * 0.5;
        }
        _ => {
            let r = Rect::from_min_max(map(orig.rect().min), map(orig.rect().max));
            let mut size = r.size();
            if orig.kind == IMAGE {
                size = vec2(orig.w, orig.h) * (size.x / orig.w).min(size.y / orig.h);
            }
            let size = size.max(min_size(orig));
            o.x = r.center().x - size.x * 0.5;
            o.y = r.center().y - size.y * 0.5;
            o.w = size.x;
            o.h = size.y;
            match orig.kind {
                DRAWING => o.scale_from(orig),
                SKETCH => {
                    let k = vec2(o.w / orig.w, (o.h - 38.).max(1.) / (orig.h - 38.).max(1.));
                    o.lines = orig
                        .lines
                        .iter()
                        .map(|l| l.iter().map(|p| [p[0] * k.x, p[1] * k.y]).collect())
                        .collect();
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shape(id: u64, kind: usize, x: f32, y: f32, w: f32, h: f32) -> Item {
        let mut o = Item::new(id, kind, x, y, String::new());
        o.w = w;
        o.h = h;
        o
    }
    #[test]
    fn picking_respects_geometry_and_stacking() {
        let mut ink = Item::new(3, DRAWING, 0., 0., String::new());
        ink.push_stroke(vec![[0., 0.], [200., 0.]], Pen::default());
        ink.wrap();
        let mut arrow = Item::new(4, ARROW, 0., 0., String::new());
        arrow.set_ends(pos2(0., 300.), pos2(200., 300.));
        let mut filled = shape(2, RECT, 500., 0., 100., 100.);
        filled.fill = 1;
        let items = vec![
            shape(1, RECT, 0., -50., 300., 400.),
            filled,
            ink,
            arrow,
            shape(5, ELLIPSE, 700., 0., 200., 100.),
            shape(6, NOTE, 1000., 0., 200., 150.),
        ];
        let at = |x, y| hit(&items, pos2(x, y), 4.);
        // The stroke sits above the hollow rectangle that contains it.
        assert_eq!(at(100., 1.), Some(Hit { id: 3, soft: false }));
        assert_eq!(at(100., 299.), Some(Hit { id: 4, soft: false }));
        // Inside the hollow rectangle away from ink: a soft hit.
        assert_eq!(at(150., 150.), Some(Hit { id: 1, soft: true }));
        assert_eq!(at(1., 150.), Some(Hit { id: 1, soft: false }));
        assert_eq!(at(550., 50.), Some(Hit { id: 2, soft: false }));
        assert_eq!(at(800., 50.), Some(Hit { id: 5, soft: true }));
        assert_eq!(at(701., 50.), Some(Hit { id: 5, soft: false }));
        assert_eq!(at(705., 5.), None, "outside the ellipse but inside its box");
        assert_eq!(at(1100., 70.), Some(Hit { id: 6, soft: false }));
        assert_eq!(at(450., 450.), None);
    }
    #[test]
    fn marquee_selects_what_it_touches() {
        let mut ink = Item::new(3, DRAWING, 0., 0., String::new());
        ink.push_stroke(vec![[0., 0.], [200., 200.]], Pen::default());
        ink.wrap();
        let items = vec![
            shape(1, RECT, 0., 0., 400., 400.),
            ink,
            shape(5, NOTE, 600., 0., 200., 150.),
        ];
        // Inside the hollow rectangle, crossing the diagonal stroke only.
        assert_eq!(brush(&items, Rect::from_min_max(pos2(80., 60.), pos2(120., 140.))), vec![3]);
        // Inside the rectangle, not touching the stroke's line though inside its box.
        assert!(brush(&items, Rect::from_min_max(pos2(150., 20.), pos2(190., 60.))).is_empty());
        // Crossing the rectangle's outline and the note.
        assert_eq!(brush(&items, Rect::from_min_max(pos2(390., 10.), pos2(650., 20.))), vec![1, 5]);
        assert_eq!(brush(&items, Rect::from_min_max(pos2(-10., -10.), pos2(900., 500.))), vec![1, 3, 5]);
    }
    #[test]
    fn snapping_aligns_edges_and_centers() {
        let others = [rr(0., 0., 100., 100.), rr(400., 300., 50., 50.)];
        let (off, guides) = snap(rr(103., 200., 80., 40.), &others, 6.);
        assert_eq!(off.x, -3., "left edge onto the right edge");
        assert_eq!(off.y, 0.);
        assert!(guides.iter().any(|g| g[0].x == 100. && g[1].x == 100.));
        let (off, guides) = snap(rr(250., 302., 80., 40.), &others, 6.);
        assert_eq!(off.y, -2., "the closest alignment wins: top onto top");
        assert!(guides.iter().any(|g| g[0].y == 300.));
        let (off, guides) = snap(rr(250., 304., 80., 40.), &others, 6.);
        assert_eq!(off.y, 1., "center onto center: 324 -> 325");
        assert!(guides.iter().any(|g| g[0].y == 325. && g[0].x == 250. && g[1].x == 450.));
        let (off, guides) = snap(rr(250., 180., 10., 10.), &others, 6.);
        assert_eq!(off, Vec2::ZERO);
        assert!(guides.is_empty());
    }
    #[test]
    fn glide_reaches_its_goal() {
        let mut e = Editor::default();
        let (mut pan, mut z) = (Vec2::ZERO, 1.);
        e.goal = Some((vec2(100., -50.), 0.5));
        assert!(e.step(&mut pan, &mut z, 0., false));
        assert!(e.step(&mut pan, &mut z, 0.1, false));
        assert!(z < 1. && z > 0.5);
        assert!(!e.step(&mut pan, &mut z, 0.5, false));
        assert_eq!((pan, z), (vec2(100., -50.), 0.5));
        // Reduced motion jumps straight to the goal.
        e.goal = Some((vec2(-10., 20.), 1.5));
        assert!(!e.step(&mut pan, &mut z, 1., true));
        assert_eq!((pan, z), (vec2(-10., 20.), 1.5));
    }
    #[test]
    fn align_distribute_and_group_scale() {
        let mut items = vec![
            shape(1, RECT, 0., 0., 100., 50.),
            shape(2, RECT, 300., 80., 60., 40.),
            shape(3, ELLIPSE, 120., 200., 80., 80.),
            shape(4, RECT, 600., 10., 50., 50.),
        ];
        items[3].locked = true;
        let ids = [1, 2, 3, 4];
        assert!(align(&mut items, &ids, Align::Top));
        assert_eq!([items[0].y, items[1].y, items[2].y], [0., 0., 0.]);
        assert_eq!(items[3].y, 10., "locked items stay");
        assert!(!align(&mut items, &ids, Align::Top), "already aligned");
        align(&mut items, &ids[..3], Align::Right);
        assert_eq!([items[0].rect().right(), items[1].rect().right(), items[2].rect().right()], [360.; 3]);
        // Equal gaps between three items, the outer two fixed.
        let mut row = vec![
            shape(1, RECT, 0., 0., 100., 50.),
            shape(2, RECT, 130., 0., 40., 50.),
            shape(3, RECT, 400., 0., 100., 50.),
        ];
        assert!(distribute(&mut row, &[1, 2, 3], true));
        assert_eq!(row[1].x, 230., "gap of 130 on both sides");
        assert_eq!((row[0].x, row[2].x), (0., 400.));
        assert!(!distribute(&mut row[..2], &[1, 2], true), "needs three");
        // Doubling the group frame doubles sizes and offsets; text only moves.
        let mut text = Item::new(5, TEXT, 90., 90., String::new());
        (text.w, text.h) = (20., 20.);
        let from = rr(0., 0., 200., 200.);
        let to = rr(0., 0., 400., 400.);
        let mut r = row[0].clone();
        scale_into(&mut r, &row[0], from, to);
        assert_eq!(r.rect(), rr(0., 0., 200., 100.));
        let mut moved = text.clone();
        scale_into(&mut moved, &text, from, to);
        assert_eq!(moved.rect(), rr(190., 190., 20., 20.));
        let mut arrow = Item::new(6, ARROW, 0., 0., String::new());
        arrow.set_ends(pos2(10., 10.), pos2(110., 60.));
        let mut a = arrow.clone();
        scale_into(&mut a, &arrow, from, to);
        let [s, e] = a.ends();
        assert!((s - pos2(20., 20.)).length() < 1e-3 && (e - pos2(220., 120.)).length() < 1e-3);
    }
}
