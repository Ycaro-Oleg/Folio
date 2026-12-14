//! Headless, egui-driven tests of board interactions: drawing with a color, creating
//! shapes, marquee selection, group moves with snapping, undo and redo, copy and paste,
//! erasing and text labels. Events go through `ctx.run` exactly like real input.
use super::*;
use selection::Gesture;

struct Rig {
    ctx: Context,
    app: App,
    r: Rect,
}
impl Rig {
    fn new() -> Self {
        let ctx = Context::default();
        let mut f = FontDefinitions::default();
        for name in ["bold", "lucide"] {
            f.families.insert(
                FontFamily::Name(name.into()),
                f.families[&FontFamily::Proportional].clone(),
            );
        }
        ctx.set_fonts(f);
        let path = Path::new(crate::terminal::root()).join("build/qa-local");
        fs::create_dir_all(&path).unwrap();
        let mut app = App {
            lib: Browser::default(),
            setup: workspace::Setup::default(),
            data: Book::default(),
            path: path.join("board-test.json"),
            texture: grain(&ctx),
            terms: HashMap::new(),
            history: None,
            focus: None,
            chosen: 0,
            tool: 0,
            source: None,
            dialog: None,
            pan: Vec2::ZERO,
            z: 1.,
            dirty: false,
            notice: String::new(),
            task: String::new(),
            allow_exit: false,
            shot: String::new(),
            frames: 0,
            pending: None,
            _lock: None,
            ed: Default::default(),
        };
        app.data.init();
        app.data.library.hidden = true;
        app.data.items.clear();
        app.data.folder = path.display().to_string();
        Self {
            ctx,
            app,
            r: rr(0., 0., 1220., 770.),
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let (app, r) = (&mut self.app, self.r);
        self.ctx.run(
            RawInput {
                screen_rect: Some(r),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| app.board(ui, r, ctx));
            },
        )
    }
    fn idle(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let ev = |pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![ev(true), ev(false)]);
        self.idle(1);
    }
    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        }
    }
    /// Hover, press at the first point, move through the rest, release at the last.
    fn press(&mut self, pts: &[Pos2]) {
        self.frame(vec![Event::PointerMoved(pts[0])]);
        self.frame(vec![Event::PointerMoved(pts[0])]);
        self.frame(vec![Event::PointerMoved(pts[0]), Self::button(pts[0], true)]);
        for p in &pts[1..] {
            self.frame(vec![Event::PointerMoved(*p)]);
        }
    }
    fn release(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at), Self::button(at, false)]);
        self.idle(2);
    }
    fn drag(&mut self, pts: &[Pos2]) {
        self.press(pts);
        self.release(*pts.last().unwrap());
    }
    /// Screen position of a board point (camera at pan 0, zoom 1, library hidden).
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let center = self.r.center() - vec2(0., 14.);
        center + self.app.pan + vec2(x, y) * self.app.z
    }
    fn item(&self, id: u64) -> &Item {
        self.app.find(id)
    }
}
const CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

#[test]
fn draw_select_move_undo_redo() {
    let mut t = Rig::new();
    t.idle(2);
    // Pen in vermilion, picked from the style panel.
    t.key(Key::P, Modifiers::NONE);
    assert_eq!(t.app.tool, tools::PEN);
    t.idle(12);
    let panel_left = t.r.right() - 18. - tools::PANEL_W;
    t.drag(&[pos2(panel_left + 25. + 30., 124. + 34. + 15.)]);
    assert_eq!(t.app.ed.pen.color, 1, "{}", t.app.notice);
    let stroke: Vec<Pos2> = (0..=12)
        .map(|i| {
            let x = i as f32 * 10.;
            t.at(-310. + x, -171. + (x * 0.06).sin() * 20.)
        })
        .collect();
    t.drag(&stroke);
    let drawing = t.app.data.items.iter().find(|o| o.kind == DRAWING).expect("free ink becomes a drawing").clone();
    assert_eq!(drawing.pen_at(0).color, 1);
    assert!(drawing.lines[0].len() > 6, "smoothed samples kept: {}", drawing.lines[0].len());
    assert!(drawing.rect().contains(pos2(-250., -160.)));

    // Two rectangles with the R tool; the tool returns to Select after each.
    t.key(Key::R, Modifiers::NONE);
    t.drag(&[t.at(0., 0.), t.at(60., 40.), t.at(120., 80.)]);
    assert_eq!(t.app.tool, tools::SELECT);
    t.key(Key::R, Modifiers::NONE);
    t.drag(&[t.at(200., 40.), t.at(250., 70.), t.at(300., 100.)]);
    let rects: Vec<u64> = t.app.data.items.iter().filter(|o| o.kind == RECT).map(|o| o.id).collect();
    assert_eq!(rects.len(), 2);
    let (a, b) = (rects[0], rects[1]);
    assert_eq!(t.item(a).rect(), rr(0., 0., 120., 80.));
    assert_eq!(t.item(b).rect(), rr(200., 40., 100., 60.));

    // Marquee from empty paper around both rectangles, not the drawing.
    t.drag(&[t.at(-30., -31.), t.at(150., 60.), t.at(330., 129.)]);
    assert_eq!(t.app.ed.selected, vec![a, b]);

    // Group move by dragging one of them.
    t.drag(&[t.at(0., 40.), t.at(20., 60.), t.at(37., 93.)]);
    assert_eq!((t.item(a).x, t.item(a).y), (37., 53.));
    assert_eq!((t.item(b).x, t.item(b).y), (237., 93.));

    // Undo restores both, redo reapplies.
    t.key(Key::Z, CMD);
    assert_eq!((t.item(a).x, t.item(a).y), (0., 0.));
    assert_eq!((t.item(b).x, t.item(b).y), (200., 40.));
    t.key(Key::Z, Modifiers { shift: true, ..CMD });
    assert_eq!((t.item(a).x, t.item(b).x), (37., 237.));
    t.key(Key::Y, CMD);
    assert_eq!(t.app.notice, "Nothing to redo");

    // Snapping: drag b so its top lands 3 px from a's top; it snaps and shows a guide.
    t.app.ed.selected.clear();
    t.idle(2);
    let from = t.at(237., 123.);
    t.press(&[from, from + vec2(10., 0.), from + vec2(20., -37.)]);
    assert!(!t.app.ed.guides.is_empty(), "guide shown while snapped");
    t.release(from + vec2(20., -37.));
    assert_eq!(t.item(b).y, t.item(a).y, "top edges aligned");
    assert!(t.app.ed.guides.is_empty());

    // Undo walks back through the snap, the move and both rectangles.
    for _ in 0..4 {
        t.key(Key::Z, CMD);
    }
    assert!(!t.app.data.items.iter().any(|o| o.kind == RECT));
    assert!(t.app.data.items.iter().any(|o| o.kind == DRAWING));
}

#[test]
fn copy_paste_duplicate_delete_erase_text() {
    let mut t = Rig::new();
    t.idle(2);
    t.key(Key::O, Modifiers::NONE);
    t.drag(&[t.at(0., 0.), t.at(160., 100.)]);
    let e = t.app.ed.selected[0];
    assert_eq!(t.item(e).kind, ELLIPSE);

    // Copy goes to the system clipboard as text; pasting it adds an offset copy.
    let out = t.frame(vec![Event::Copy]);
    let copied = out
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            OutputCommand::CopyText(s) => Some(s.clone()),
            _ => None,
        })
        .expect("copied to the clipboard");
    t.frame(vec![Event::Paste(copied)]);
    t.idle(1);
    assert_eq!(t.app.data.items.len(), 2);
    let pasted = t.app.ed.selected[0];
    assert_ne!(pasted, e);
    assert_eq!(t.item(pasted).x, t.item(e).x + 28.);

    // Duplicate, delete, and undo the delete.
    t.key(Key::D, CMD);
    assert_eq!(t.app.data.items.len(), 3);
    t.key(Key::Delete, Modifiers::NONE);
    assert_eq!(t.app.data.items.len(), 2);
    t.key(Key::Z, CMD);
    assert_eq!(t.app.data.items.len(), 3);

    // Plain text pasted on the board becomes a text label.
    t.frame(vec![Event::Paste("Ship the onboarding flow".into())]);
    t.idle(1);
    let label = t.app.data.items.iter().find(|o| o.kind == TEXT).unwrap();
    assert_eq!(label.body, "Ship the onboarding flow");

    // A quick stroke, then the eraser removes it.
    t.key(Key::P, Modifiers::NONE);
    t.drag(&[t.at(-300., -200.), t.at(-250., -190.), t.at(-200., -200.)]);
    assert!(t.app.data.items.iter().any(|o| o.kind == DRAWING));
    t.key(Key::E, Modifiers::NONE);
    t.press(&[t.at(-250., -240.), t.at(-250., -200.), t.at(-250., -160.)]);
    assert!(!t.app.ed.erasing.is_empty(), "previewed before release");
    t.release(t.at(-250., -160.));
    assert!(!t.app.data.items.iter().any(|o| o.kind == DRAWING));

    // Text tool: click to place, type, Escape to finish.
    t.key(Key::T, Modifiers::NONE);
    t.drag(&[t.at(90., 260.)]);
    let id = t.app.ed.editing.expect("editing the new label");
    t.idle(2);
    t.frame(vec![Event::Text("Hello".into())]);
    t.idle(1);
    t.key(Key::Escape, Modifiers::NONE);
    assert_eq!(t.app.ed.editing, None);
    assert_eq!(t.item(id).body, "Hello");
    assert!(t.item(id).w > 40.);
    assert!(matches!(t.app.ed.gesture, Gesture::Idle));
}
