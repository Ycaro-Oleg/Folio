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
    /// Moving the selection; positions at the start so snapping never drifts.
    Move { from: Pos2, start: Vec<(u64, f32, f32)> },
    Resize { id: u64, handle: usize, from: Pos2, orig: Item },
    /// Dragging one end of an arrow.
    Endpoint { id: u64, end: usize },
    /// A stroke in progress, in sheet coordinates (`sheet`) or board coordinates.
    Draw { sheet: Option<u64>, pts: Vec<[f32; 2]>, pen: Pen },
    Erase { last: Pos2 },
    /// Rectangle, ellipse or arrow being dragged out.
    Create { kind: usize, from: Pos2, to: Pos2 },
    Pan,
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
    /// Advance the camera glide. Returns true while animating.
    pub(crate) fn step(&mut self, pan: &mut Vec2, z: &mut f32, now: f64) -> bool {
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
/// Topmost item at `p` (board units). `tol` is the pick distance in board units.
pub(crate) fn hit(items: &[Item], p: Pos2, tol: f32) -> Option<Hit> {
    for o in items.iter().rev() {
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
    None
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
        assert!(e.step(&mut pan, &mut z, 0.));
        assert!(e.step(&mut pan, &mut z, 0.1));
        assert!(z < 1. && z > 0.5);
        assert!(!e.step(&mut pan, &mut z, 0.5));
        assert_eq!((pan, z), (vec2(100., -50.), 0.5));
    }
}
