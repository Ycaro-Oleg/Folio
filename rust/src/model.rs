//! Board data: items, links and the persisted per-stroke and per-shape styles.
//!
//! Every field added after the first release carries `#[serde(default)]` so older
//! `library.json` files (strokes stored only as `lines: Vec<Vec<[f32; 2]>>`) keep loading.
use super::*;

/// Ink style for one stroke, shape outline or text label.
///
/// `color` indexes [`crate::ink::INKS`], `size` is the S/M/L step (0..=2) and `marker`
/// turns a stroke into a translucent highlighter.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Pen {
    #[serde(default)]
    pub(crate) color: u8,
    #[serde(default = "medium")]
    pub(crate) size: u8,
    #[serde(default)]
    pub(crate) marker: bool,
}
fn medium() -> u8 {
    1
}
impl Default for Pen {
    fn default() -> Self {
        Self {
            color: 0,
            size: 1,
            marker: false,
        }
    }
}

/// Where one end of an arrow is attached to another item (see links.rs).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Bind {
    /// The item this end follows.
    pub(crate) to: u64,
    /// Anchor inside the item's box, 0..1 on each axis. Only precise bindings use it.
    #[serde(default = "middle")]
    pub(crate) at: [f32; 2],
    /// Precise: the end sits exactly on `at` (Alt while dropping). Otherwise the arrow aims at
    /// the item's center and stops just outside its outline, on the edge facing the other end.
    #[serde(default)]
    pub(crate) precise: bool,
}
fn middle() -> [f32; 2] {
    [0.5, 0.5]
}
fn unbound(b: &[Option<Bind>; 2]) -> bool {
    b.iter().all(Option::is_none)
}
fn is_zero(v: &u8) -> bool {
    *v == 0
}
fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
pub(crate) struct Item {
    #[serde(default)]
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) tint: usize,
    #[serde(default)]
    pub(crate) font: usize,
    #[serde(default)]
    pub(crate) monitor: bool,
    pub(crate) id: u64,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) kind: usize,
    pub(crate) folder: String,
    pub(crate) body: String,
    /// Strokes in item-local coordinates. Sketches measure from the top-left of the
    /// drawing area (below the 38 px header); drawings and arrows from the item origin.
    pub(crate) lines: Vec<Vec<[f32; 2]>>,
    /// Style of each stroke in `lines`, by index. Missing entries use [`Pen::default`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) styles: Vec<Pen>,
    /// Outline and text style of rectangles, ellipses, arrows and text labels.
    #[serde(default)]
    pub(crate) pen: Pen,
    /// Rectangles and ellipses: 0 outline, 1 tinted, 2 solid.
    /// Arrows: 0 arrowhead at the end, 1 plain line, 2 arrowheads at both ends.
    #[serde(default)]
    pub(crate) fill: u8,
    /// Arrows: what the start and the end are attached to. `lines[0]` always holds the
    /// resolved path, so code that ignores bindings still sees where the arrow is.
    #[serde(default, skip_serializing_if = "unbound")]
    pub(crate) binds: [Option<Bind>; 2],
    /// Arrows: 0 straight, 1 a gentle curve that leaves and enters perpendicular to the edges.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) route: u8,
    /// Locked items cannot be moved, resized, erased or deleted until unlocked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) locked: bool,
    /// Labels of the links that start at this item, keyed by the other item's id. They live
    /// on the item so they travel with its project, its undo history and copy and paste.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) link_labels: Vec<(u64, String)>,
}
pub(crate) const SKETCH: usize = 4;
pub(crate) const NOTE: usize = 5;
// IMAGE (6) is defined in context.rs.
/// Rounded rectangle drawn directly on the board.
pub(crate) const RECT: usize = 7;
pub(crate) const ELLIPSE: usize = 8;
/// Arrow or line, straight or curved (`route`). `lines[0]` holds its path from end to end;
/// bound ends (`binds`) follow the items they attach to (see links.rs).
pub(crate) const ARROW: usize = 9;
/// Free text label.
pub(crate) const TEXT: usize = 10;
/// Free-hand ink drawn on the board outside any sketch sheet.
pub(crate) const DRAWING: usize = 11;
/// Titled region that organizes the board; its title lives in `label` (see frame.rs).
pub(crate) const FRAME: usize = 12;
/// Space kept around ink and arrow geometry inside their bounding box.
pub(crate) const PAD: f32 = 14.;

/// Lucide glyph for an item kind (sidebar rows, headers).
pub(crate) fn glyph(kind: usize) -> &'static str {
    match kind {
        SKETCH => "notebook-pen",
        NOTE => "sticky-note",
        IMAGE => "image",
        RECT => "square",
        ELLIPSE => "circle",
        ARROW => "move-up-right",
        TEXT => "type",
        DRAWING => "pencil",
        FRAME => "frame",
        _ => "square-terminal",
    }
}

impl Item {
    pub(crate) fn name(&self) -> &str {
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
            RECT => "Rectangle",
            ELLIPSE => "Ellipse",
            ARROW => {
                if self.fill == 1 {
                    "Line"
                } else {
                    "Arrow"
                }
            }
            TEXT => "Text",
            DRAWING => "Drawing",
            FRAME => "Frame",
            k => NAMES.get(k).copied().unwrap_or("Item"),
        }
    }
    /// Drawn straight on the board without a card header: shapes, arrows, text, ink and frames.
    pub(crate) fn is_shape(&self) -> bool {
        self.kind >= RECT
    }
    pub(crate) fn rect(&self) -> Rect {
        rr(self.x, self.y, self.w, self.h)
    }
    pub(crate) fn new(id: u64, k: usize, x: f32, y: f32, folder: String) -> Self {
        let (w, h) = match k {
            NOTE => (238., 190.),
            SKETCH => (465., 338.),
            RECT => (200., 130.),
            ELLIPSE => (180., 130.),
            ARROW | DRAWING => (2. * PAD, 2. * PAD),
            TEXT => (36., 34.),
            FRAME => (crate::frame::DEFAULT.x, crate::frame::DEFAULT.y),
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
    /// Style of stroke `i`, falling back to the default pen for strokes saved before styles existed.
    pub(crate) fn pen_at(&self, i: usize) -> Pen {
        self.styles.get(i).copied().unwrap_or_default()
    }
    pub(crate) fn push_stroke(&mut self, points: Vec<[f32; 2]>, pen: Pen) {
        self.styles.resize(self.lines.len(), Pen::default());
        self.lines.push(points);
        self.styles.push(pen);
    }
    pub(crate) fn remove_stroke(&mut self, i: usize) {
        if i < self.styles.len() {
            self.styles.remove(i);
        }
        if i < self.lines.len() {
            self.lines.remove(i);
        }
    }
    /// Offset of the drawing area inside the item (sketches draw below their header).
    pub(crate) fn ink_origin(&self) -> Vec2 {
        if self.kind == SKETCH {
            vec2(0., 38.)
        } else {
            Vec2::ZERO
        }
    }
    /// Re-fit an ink drawing or arrow around its geometry, keeping it in place on the board.
    pub(crate) fn wrap(&mut self) {
        let mut b = Rect::NOTHING;
        let mut pad: f32 = 4.;
        for (i, line) in self.lines.iter().enumerate() {
            pad = pad.max(ink::radius(self.stroke_pen(i)) + 4.);
            for pt in line {
                b.extend_with(Pos2::from(*pt));
            }
        }
        if b.min.x > b.max.x {
            return;
        }
        let pad = pad.max(PAD);
        let shift = b.min.to_vec2() - vec2(pad, pad);
        for pt in self.lines.iter_mut().flatten() {
            pt[0] -= shift.x;
            pt[1] -= shift.y;
        }
        self.x += shift.x;
        self.y += shift.y;
        self.w = b.width() + 2. * pad;
        self.h = b.height() + 2. * pad;
    }
    /// Pen used to draw stroke `i`: arrows use the item pen, ink uses per-stroke styles.
    pub(crate) fn stroke_pen(&self, i: usize) -> Pen {
        if self.kind == ARROW {
            self.pen
        } else {
            self.pen_at(i)
        }
    }
    /// Scale the geometry of `orig` (ink or arrow) into this item's current rect.
    pub(crate) fn scale_from(&mut self, orig: &Item) {
        let sx = (self.w - 2. * PAD).max(1.) / (orig.w - 2. * PAD).max(1.);
        let sy = (self.h - 2. * PAD).max(1.) / (orig.h - 2. * PAD).max(1.);
        self.lines = orig
            .lines
            .iter()
            .map(|l| {
                l.iter()
                    .map(|p| [PAD + (p[0] - PAD) * sx, PAD + (p[1] - PAD) * sy])
                    .collect()
            })
            .collect();
    }
    /// Arrow endpoints in board coordinates.
    pub(crate) fn ends(&self) -> [Pos2; 2] {
        let o = vec2(self.x, self.y);
        let l = self.lines.first();
        let a = l.and_then(|l| l.first()).copied().unwrap_or([PAD, PAD]);
        let b = l.and_then(|l| l.last()).copied().unwrap_or([PAD, PAD]);
        [Pos2::from(a) + o, Pos2::from(b) + o]
    }
    /// Set arrow endpoints in board coordinates and re-fit the box. Curved and bound arrows
    /// recompute their path from these ends with `links::reroute`.
    pub(crate) fn set_ends(&mut self, a: Pos2, b: Pos2) {
        self.set_path(&[a, b]);
    }
    /// Arrow path in board coordinates (two points when straight, more when curved).
    pub(crate) fn path(&self) -> Vec<Pos2> {
        let o = vec2(self.x, self.y);
        match self.lines.first() {
            Some(l) if !l.is_empty() => l.iter().map(|p| Pos2::from(*p) + o).collect(),
            _ => vec![pos2(PAD, PAD) + o; 2],
        }
    }
    /// Replace the arrow path (board coordinates) and re-fit the box.
    pub(crate) fn set_path(&mut self, pts: &[Pos2]) {
        self.x = 0.;
        self.y = 0.;
        self.lines = vec![pts.iter().map(|p| (*p).into()).collect()];
        self.wrap();
    }
    /// PNG of a sketch sheet or ink drawing at 2x, matching what the board shows.
    pub(crate) fn image(&self) -> Result<Vec<u8>, String> {
        if self.lines.iter().all(|s| s.is_empty()) {
            return Err("Draw on the sketch before linking it.".into());
        }
        let h = self.h - self.ink_origin().y;
        let mut pix = tiny_skia::Pixmap::new((self.w * 2.) as u32, (h * 2.) as u32)
            .ok_or("Invalid sketch size")?;
        // Linked and exported images stay on Paper whatever the board theme.
        let [r, g, b, _] = LIGHT.sheet.to_array();
        pix.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        ink::raster(&mut pix, self, 2.);
        pix.encode_png().map_err(|e| e.to_string())
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Book {
    #[serde(default)]
    pub(crate) library: Library,
    pub(crate) items: Vec<Item>,
    pub(crate) links: Vec<(u64, u64)>,
    pub(crate) next: u64,
    pub(crate) folder: String,
}
impl Default for Book {
    fn default() -> Self {
        let folder = format!("{}/data/Projects/Sketchbook", crate::terminal::root());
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

#[cfg(test)]
mod tests {
    use super::*;
    /// A board saved before styles, shapes and ink existed must keep loading unchanged.
    #[test]
    fn old_board_format_loads() {
        let old = r#"{"items":[{"id":1,"x":-390.0,"y":-152.0,"w":465.0,"h":338.0,"kind":4,
            "folder":"C:/p","body":"","lines":[[[10.0,10.0],[40.0,30.0]],[[5.0,5.0]]]},
            {"label":"","tint":0,"font":0,"monitor":false,"id":2,"x":114.0,"y":-114.0,
            "w":238.0,"h":190.0,"kind":5,"folder":"C:/p","body":"hello","lines":[]}],
            "links":[[1,2]],"next":3,"folder":"C:/p"}"#;
        let book: Book = serde_json::from_str(old).unwrap();
        assert_eq!(book.items.len(), 2);
        let sketch = &book.items[0];
        assert_eq!(sketch.lines.len(), 2);
        assert!(sketch.styles.is_empty());
        assert_eq!(sketch.pen_at(1), Pen::default());
        assert_eq!(sketch.pen, Pen::default());
        assert_eq!(book.items[1].body, "hello");
        assert_eq!(book.links, vec![(1, 2)]);
        // A partial pen (older styles) fills in the medium size.
        let pen: Pen = serde_json::from_str(r#"{"color":3}"#).unwrap();
        assert_eq!((pen.color, pen.size, pen.marker), (3, 1, false));
        // Round trip keeps the new fields.
        let mut item = book.items[0].clone();
        item.push_stroke(
            vec![[1., 1.], [2., 2.]],
            Pen {
                color: 2,
                size: 2,
                marker: true,
            },
        );
        let back: Item = serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
        assert_eq!(back, item);
        assert_eq!(back.styles.len(), 3);
        assert!(back.pen_at(2).marker);
    }
    #[test]
    fn strokes_keep_styles_aligned() {
        let mut o = Item::new(1, SKETCH, 0., 0., String::new());
        // An agent appended a stroke without a style.
        o.lines.push(vec![[0., 0.], [5., 5.]]);
        let red = Pen {
            color: 1,
            ..Pen::default()
        };
        o.push_stroke(vec![[1., 1.]], red);
        assert_eq!(o.pen_at(0), Pen::default());
        assert_eq!(o.pen_at(1), red);
        o.remove_stroke(0);
        assert_eq!(o.pen_at(0), red);
        assert_eq!(o.lines.len(), 1);
    }
    #[test]
    fn arrows_wrap_their_geometry() {
        let mut a = Item::new(1, ARROW, 0., 0., String::new());
        a.set_ends(pos2(100., 50.), pos2(300., 250.));
        let [s, e] = a.ends();
        assert!((s - pos2(100., 50.)).length() < 1e-3);
        assert!((e - pos2(300., 250.)).length() < 1e-3);
        assert!(a.rect().contains(s) && a.rect().contains(e));
        assert!((a.w - (200. + 2. * PAD)).abs() < 1e-3);
    }
}
