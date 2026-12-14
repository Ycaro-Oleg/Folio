//! Headless, egui-driven tests of board interactions: drawing with a color, creating
//! shapes, marquee selection, group moves with snapping, undo and redo, copy and paste,
//! erasing and text labels. Events go through `ctx.run` exactly like real input.
use super::*;
use selection::Gesture;

struct Rig {
    ctx: Context,
    app: App,
    r: Rect,
    /// Modifier keys held during the next frames.
    mods: Modifiers,
    /// Recolor legacy Paper colors after each frame, as the app does on Night paper.
    night: bool,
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
        let mut app = App::headless(&ctx, path.join("board-test.json"));
        app.data.library.hidden = true;
        app.data.items.clear();
        app.data.folder = path.display().to_string();
        Self {
            ctx,
            app,
            r: rr(0., 0., 1220., 770.),
            mods: Modifiers::NONE,
            night: false,
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let (app, r, night) = (&mut self.app, self.r, self.night);
        self.ctx.run(
            RawInput {
                screen_rect: Some(r),
                modifiers: self.mods,
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| app.board(ui, r, ctx));
                if night {
                    theme::remap_legacy(ctx);
                }
            },
        )
    }
    /// Click (press and release in place) at `at`.
    fn click(&mut self, at: Pos2) {
        self.drag(&[at]);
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

#[test]
fn handles_endpoints_and_camera() {
    let mut t = Rig::new();
    t.idle(2);
    // Resize a rectangle from its bottom-right handle.
    t.key(Key::R, Modifiers::NONE);
    t.drag(&[t.at(0., 0.), t.at(60., 40.), t.at(120., 80.)]);
    let rect = t.app.ed.selected[0];
    let se = t.at(124., 84.);
    t.drag(&[se, se + vec2(20., 10.), se + vec2(40., 20.)]);
    assert_eq!(t.item(rect).rect(), rr(0., 0., 160., 100.));
    // Shift keeps the proportions of the original box.
    let se = t.at(164., 104.);
    t.mods = Modifiers::SHIFT;
    t.drag(&[se, se + vec2(40., 5.), se + vec2(80., 10.)]);
    t.mods = Modifiers::NONE;
    let r = t.item(rect).rect();
    assert!((r.width() / r.height() - 1.6).abs() < 0.01, "{r:?}");
    t.key(Key::Z, CMD);
    assert_eq!(t.item(rect).rect(), rr(0., 0., 160., 100.));

    // Drag an arrow's end point.
    t.key(Key::A, Modifiers::NONE);
    t.drag(&[t.at(0., 200.), t.at(100., 200.), t.at(200., 200.)]);
    let arrow = t.app.ed.selected[0];
    assert_eq!(t.item(arrow).ends(), [pos2(0., 200.), pos2(200., 200.)]);
    t.drag(&[t.at(200., 200.), t.at(200., 250.), t.at(200., 300.)]);
    assert_eq!(t.item(arrow).ends(), [pos2(0., 200.), pos2(200., 300.)]);

    // Hold Space and drag to pan; the board does not change.
    let before = t.app.data.items.clone();
    let space = |pressed| Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Space),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    t.frame(vec![space(true)]);
    let from = t.at(-200., 150.);
    t.press(&[from, from + vec2(30., 15.), from + vec2(60., 30.)]);
    t.release(from + vec2(60., 30.));
    t.frame(vec![space(false)]);
    assert_eq!(t.app.pan, vec2(60., 30.));
    assert_eq!(t.app.data.items, before);

    // The wheel zooms around the cursor.
    let cursor = t.at(100., 50.);
    t.frame(vec![Event::PointerMoved(cursor)]);
    for _ in 0..3 {
        t.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., 60.),
            modifiers: Modifiers::NONE,
        }]);
    }
    t.idle(30);
    assert!(t.app.z > 1.1, "zoomed in: {}", t.app.z);
    let center = t.r.center() - vec2(0., 14.);
    let under = (cursor - center - t.app.pan) / t.app.z;
    assert!((under - vec2(100., 50.)).length() < 0.5, "{under:?}");

    // Shift+1 glides to fit everything.
    t.key(Key::Num1, Modifiers::SHIFT);
    t.idle(20);
    let b = t.app.data.items.iter().fold(Rect::NOTHING, |b, o| b.union(o.rect()));
    let (pan, z) = t.app.framing(t.r, b, 1.1);
    assert!((t.app.z - z).abs() < 1e-3 && (t.app.pan - pan).length() < 0.5);
}

/// Screen point on an item's outline: the middle of its bottom edge.
fn bottom(t: &Rig, id: u64) -> Pos2 {
    let r = t.item(id).rect();
    t.at(r.center().x, r.bottom())
}

#[test]
fn bound_arrows_follow_unbind_and_undo() {
    let mut t = Rig::new();
    t.idle(2);
    t.key(Key::R, Modifiers::NONE);
    t.drag(&[t.at(0., 0.), t.at(60., 40.), t.at(120., 80.)]);
    let a = t.app.ed.selected[0];
    t.key(Key::R, Modifiers::NONE);
    t.drag(&[t.at(300., 0.), t.at(360., 40.), t.at(420., 80.)]);
    let b = t.app.ed.selected[0];

    // An arrow dragged from inside one rectangle to inside the other binds both ends and
    // starts and stops just outside their edges. "Curved" in the style panel bends it.
    t.key(Key::A, Modifiers::NONE);
    t.idle(12);
    let panel_left = t.r.right() - 18. - tools::PANEL_W;
    t.click(pos2(panel_left + 10. + 90. + 44., 124. + 34. * 4. + 15.));
    assert_eq!((t.app.ed.route, t.app.tool), (1, tools::shape_tool(ARROW)));
    t.press(&[t.at(60., 40.), t.at(200., 40.), t.at(360., 40.)]);
    assert_eq!(t.app.ed.bind_hint.map(|h| h.0), Some(b), "target highlighted while dragging");
    t.release(t.at(360., 40.));
    let arrow = t.app.ed.selected[0];
    let o = t.item(arrow);
    assert_eq!(o.binds.map(|b| b.map(|b| b.to)), [Some(a), Some(b)]);
    let [s, e] = o.ends();
    assert!((s - pos2(128., 40.)).length() < 0.5 && (e - pos2(292., 40.)).length() < 0.5, "{s:?} {e:?}");
    assert!(o.route == 1 && o.path().len() > 2, "curved");
    assert!(t.app.ed.bind_hint.is_none());

    // Moving b drags the arrow's end along; a's end stays bound.
    t.drag(&[bottom(&t, b), bottom(&t, b) + vec2(0., 100.), bottom(&t, b) + vec2(0., 200.)]);
    assert_eq!(t.item(b).rect(), rr(300., 200., 120., 80.));
    let [s2, e2] = t.item(arrow).ends();
    let rb = t.item(b).rect();
    assert!(rb.expand(9.).contains(e2) && !rb.contains(e2), "end follows b: {e2:?}");
    assert!(t.item(a).rect().expand(9.).contains(s2), "start stays on a: {s2:?}");

    // Undo puts b back and the arrow with it.
    t.key(Key::Z, CMD);
    assert_eq!(t.item(b).rect(), rr(300., 0., 120., 80.));
    assert!((t.item(arrow).ends()[1] - pos2(292., 40.)).length() < 0.5);

    // Dragging the end away into empty paper unbinds it there.
    t.app.ed.selected = vec![arrow];
    t.idle(2);
    let end = t.at(292., 40.);
    t.drag(&[end, end + vec2(0., 100.), t.at(250., 260.)]);
    let o = t.item(arrow);
    assert!(o.binds[1].is_none() && o.binds[0].is_some());
    assert!((o.ends()[1] - pos2(250., 260.)).length() < 0.5);
    // Dropping it back on b binds again.
    let end = t.at(250., 260.);
    t.drag(&[end, end + vec2(40., -100.), t.at(330., 50.)]);
    assert_eq!(t.item(arrow).binds[1].map(|b| b.to), Some(b));

    // Deleting a leaves the arrow with a free start where it was.
    let start = t.item(arrow).ends()[0];
    t.app.ed.selected = vec![a];
    t.key(Key::Delete, Modifiers::NONE);
    t.idle(1);
    let o = t.item(arrow);
    assert!(o.binds[0].is_none());
    assert!((o.ends()[0] - start).length() < 0.5);
    // ...and undo brings a back with the binding.
    t.key(Key::Z, CMD);
    assert_eq!(t.item(arrow).binds[0].map(|b| b.to), Some(a));
}

#[test]
fn group_resize_align_distribute_lock() {
    let mut t = Rig::new();
    t.idle(2);
    let mut ids = vec![];
    for (x, y) in [(0., 0.), (200., 100.)] {
        t.key(Key::R, Modifiers::NONE);
        t.drag(&[t.at(x, y), t.at(x + 50., y + 25.), t.at(x + 100., y + 50.)]);
        ids.push(t.app.ed.selected[0]);
    }
    let (a, b) = (ids[0], ids[1]);
    t.drag(&[t.at(-40., -40.), t.at(100., 60.), t.at(330., 180.)]);
    assert_eq!(t.app.ed.selected, vec![a, b]);

    // The group frame is the union of the item frames (4 px) plus 5 px; dragging its
    // bottom-right handle by its own size doubles everything from the top-left corner.
    let se = t.at(309., 159.);
    t.drag(&[se, se + vec2(150., 80.), se + vec2(318., 168.)]);
    assert_eq!(t.item(a).rect(), rr(9., 9., 200., 100.));
    assert_eq!(t.item(b).rect(), rr(409., 209., 200., 100.));
    t.key(Key::Z, CMD);
    assert_eq!(t.item(a).rect(), rr(0., 0., 100., 50.));
    assert_eq!(t.item(b).rect(), rr(200., 100., 100., 50.));

    // Alt+W aligns tops; Alt+D aligns right edges.
    t.key(Key::W, Modifiers::ALT);
    assert_eq!((t.item(a).y, t.item(b).y), (0., 0.));
    t.key(Key::D, Modifiers::ALT);
    assert_eq!((t.item(a).rect().right(), t.item(b).rect().right()), (300., 300.));
    t.key(Key::Z, CMD);
    t.key(Key::Z, CMD);
    assert_eq!(t.item(b).rect(), rr(200., 100., 100., 50.));

    // Distribute needs three: add one and spread them horizontally from the palette path.
    t.key(Key::O, Modifiers::NONE);
    t.drag(&[t.at(600., 0.), t.at(640., 30.), t.at(700., 50.)]);
    let c = t.app.ed.selected[0];
    t.app.ed.selected = vec![a, b, c];
    assert!(t.app.arrange_commands().iter().any(|r| r.1 == "Distribute horizontally"));
    t.app.arrange(tools::Arrange::Spread(true));
    t.idle(2);
    assert_eq!(t.item(b).x, 300., "equal 200 px gaps");

    // Shift+L locks: the selection no longer moves, nudges or deletes.
    t.key(Key::L, Modifiers::SHIFT);
    assert!([a, b, c].iter().all(|id| t.item(*id).locked));
    let before = t.app.data.items.clone();
    t.drag(&[bottom(&t, a), bottom(&t, a) + vec2(30., 30.), bottom(&t, a) + vec2(60., 60.)]);
    t.key(Key::ArrowRight, Modifiers::NONE);
    t.key(Key::Delete, Modifiers::NONE);
    assert_eq!(t.app.data.items, before);
    t.app.ed.selected = vec![a, b, c];
    t.key(Key::L, Modifiers::SHIFT);
    assert!(![a, b, c].iter().any(|id| t.item(*id).locked));
}

#[test]
fn links_select_label_delete_undo() {
    let mut t = Rig::new();
    t.idle(2);
    for (id, x) in [(1, -300.), (2, 180.)] {
        let mut o = Item::new(id, RECT, x, -40., String::new());
        (o.w, o.h) = (120., 80.);
        t.app.data.items.push(o);
    }
    t.app.data.next = 3;
    t.app.data.links = vec![(1, 2)];
    t.idle(3);

    // Hovering the link lights it up; clicking selects it (and clears item selection).
    t.app.ed.selected = vec![1];
    let mid = t.at(0., 0.);
    t.frame(vec![Event::PointerMoved(mid)]);
    t.frame(vec![Event::PointerMoved(mid)]);
    assert_eq!(t.app.ed.hover_link, Some((1, 2)));
    t.click(mid);
    assert_eq!(t.app.ed.link, Some((1, 2)));
    assert!(t.app.ed.selected.is_empty());

    // Enter labels it; Enter again keeps the text.
    t.key(Key::Enter, Modifiers::NONE);
    assert!(t.app.ed.label.is_some());
    t.idle(1);
    t.frame(vec![Event::Text("uses".into())]);
    t.key(Key::Enter, Modifiers::NONE);
    t.idle(2);
    assert!(t.app.ed.label.is_none());
    assert_eq!(links::label_of(&t.app.data.items, (1, 2)), Some("uses"));

    // Delete removes the selected link and its label; undo restores both.
    t.key(Key::Delete, Modifiers::NONE);
    assert!(t.app.data.links.is_empty());
    assert_eq!(t.app.data.items.len(), 2, "items stay");
    assert!(t.app.notice.starts_with("Link removed"));
    assert_eq!(links::label_of(&t.app.data.items, (1, 2)), None);
    t.key(Key::Z, CMD);
    assert_eq!(t.app.data.links, vec![(1, 2)]);
    assert_eq!(links::label_of(&t.app.data.items, (1, 2)), Some("uses"));

    // Escape clears the link selection.
    t.click(mid);
    assert_eq!(t.app.ed.link, Some((1, 2)));
    t.key(Key::Escape, Modifiers::NONE);
    assert_eq!(t.app.ed.link, None);
}

/// Frame times on a large board: 2,000 shapes and 300 strokes of 200 points, tessellated
/// like a real frame, zoomed out (hundreds visible) and at 100%, on Paper and Night.
/// Run with `-- --nocapture large_board` to see the numbers.
#[test]
fn large_board_frame_times() {
    use std::time::Instant;
    let mut t = Rig::new();
    let mut items = vec![];
    let mut id = 0;
    for i in 0..2000 {
        id += 1;
        let (col, row) = ((i % 50) as f32, (i / 50) as f32);
        let kind = [RECT, ELLIPSE, RECT, ARROW][i % 4];
        let mut o = Item::new(id, kind, col * 160. - 4000., row * 120. - 2400., String::new());
        if kind == ARROW {
            o.set_ends(pos2(o.x, o.y), pos2(o.x + 110., o.y + 70.));
        } else {
            (o.w, o.h) = (120., 80.);
            o.fill = (i % 3) as u8;
            if i % 3 == 0 {
                o.body = format!("Step {i}");
            }
        }
        o.pen.color = (i % 6) as u8;
        items.push(o);
    }
    for k in 0..300 {
        id += 1;
        let mut o = Item::new(id, DRAWING, 0., 0., String::new());
        let (x0, y0) = ((k % 20) as f32 * 400. - 4000., (k / 20) as f32 * 320. - 2400.);
        let line: Vec<[f32; 2]> = (0..200)
            .map(|j| {
                let s = j as f32;
                [x0 + s * 1.6, y0 + (s * 0.11 + k as f32).sin() * 40.]
            })
            .collect();
        o.push_stroke(line, Pen { color: (k % 6) as u8, size: 1, marker: k % 7 == 0 });
        o.wrap();
        items.push(o);
    }
    t.app.data.next = id + 1;
    let measure = |t: &mut Rig, n: u32| {
        let at = t.at(0., 0.);
        let start = Instant::now();
        for i in 0..n {
            // Moving the pointer keeps hover and hit testing honest.
            let out = t.frame(vec![Event::PointerMoved(at + vec2(i as f32, 0.))]);
            let _ = t.ctx.tessellate(out.shapes, out.pixels_per_point);
        }
        start.elapsed().as_secs_f64() * 1000. / n as f64
    };
    let mut report = vec![];
    // Where the time goes when zoomed out: the paper alone, shapes alone, ink alone.
    for (name, keep) in [("empty", 0), ("shapes only", 1), ("ink only", 2)] {
        t.app.data.items = items.iter().filter(|o| keep == 1 && o.kind != DRAWING || keep == 2 && o.kind == DRAWING).cloned().collect();
        t.app.z = 0.28;
        t.idle(3);
        report.push(format!("{name} zoomed out: {:.1} ms", measure(&mut t, 20)));
    }
    t.app.data.items = items;
    for night in [false, true] {
        theme::set_theme(if night { NIGHT } else { LIGHT });
        t.night = night;
        for (name, z) in [("zoomed out", 0.28), ("100%", 1.)] {
            t.app.z = z;
            t.app.pan = Vec2::ZERO;
            t.idle(3);
            let ms = measure(&mut t, 20);
            report.push(format!("{} {name}: {ms:.1} ms/frame", if night { "Night" } else { "Paper" }));
            assert!(ms < 400., "{name}: {ms:.1} ms per frame");
        }
    }
    // Panning and zooming change the camera every frame.
    theme::set_theme(LIGHT);
    t.night = false;
    for (name, step) in [("panning", (vec2(7., 3.), 1.)), ("zooming", (Vec2::ZERO, 1.02))] {
        t.app.z = 0.28;
        t.app.pan = Vec2::ZERO;
        t.idle(3);
        let start = Instant::now();
        for _ in 0..20 {
            t.app.pan += step.0;
            t.app.z = (t.app.z * step.1).min(2.);
            let out = t.frame(vec![]);
            let _ = t.ctx.tessellate(out.shapes, out.pixels_per_point);
        }
        report.push(format!("Paper {name} zoomed out: {:.1} ms/frame", start.elapsed().as_secs_f64() * 1000. / 20.));
    }
    theme::set_theme(LIGHT);
    // The undo snapshot check that runs on idle frames.
    let start = Instant::now();
    for _ in 0..20 {
        t.app.ed.history.commit(&t.app.data);
    }
    report.push(format!("history check: {:.2} ms", start.elapsed().as_secs_f64() * 1000. / 20.));
    eprintln!("large board ({} items): {}", t.app.data.items.len(), report.join(", "));
}

/// A rectangle with a fill, so a press inside it grabs it.
fn solid(id: u64, x: f32, y: f32) -> Item {
    let mut o = Item::new(id, RECT, x, y, String::new());
    (o.w, o.h, o.fill) = (100., 80., 1);
    o
}

#[test]
fn frames_create_carry_adopt_release_nest_and_undo() {
    let mut t = Rig::new();
    t.idle(2);
    // The Frame tool: a drag frames that area, named Frame 1, then back to Select.
    t.key(Key::F, Modifiers::NONE);
    assert_eq!(t.app.tool, tools::T_FRAME);
    t.drag(&[t.at(-300., -200.), t.at(-100., 0.), t.at(100., 150.)]);
    let f = t.app.data.items.iter().find(|o| o.kind == FRAME).expect("a frame").clone();
    assert_eq!((f.x, f.y, f.w, f.h), (-300., -200., 400., 350.));
    assert_eq!(f.label, "Frame 1");
    assert_eq!((t.app.tool, t.app.ed.selected.clone()), (tools::SELECT, vec![f.id]));
    // A click with the tool places a default frame, named Frame 2.
    t.key(Key::F, Modifiers::NONE);
    t.click(t.at(400., 120.));
    let g = t.app.data.items.iter().find(|o| o.kind == FRAME && o.id != f.id).unwrap().clone();
    assert_eq!((g.label.as_str(), g.w, g.h), ("Frame 2", frame::DEFAULT.x, frame::DEFAULT.y));
    assert_eq!(g.rect().center(), pos2(400., 120.));
    t.app.data.items.retain(|o| o.id != g.id);

    // Items fully inside belong to the frame; the one outside does not.
    let (inner, outer) = (t.app.data.next, t.app.data.next + 1);
    t.app.data.items.push(solid(inner, -250., -100.));
    t.app.data.items.push(solid(outer, 300., 0.));
    t.app.data.next += 2;
    t.app.ed.selected.clear();
    t.idle(3);
    let owners = frame::owners(&t.app.data.items);
    assert_eq!((owners.get(&inner), owners.get(&outer)), (Some(&f.id), None));

    // Dragging the frame by its border carries its members; one undo step puts all back.
    t.mods = CMD; // No snapping, so the offsets are exact.
    t.drag(&[t.at(-300., 60.), t.at(-250., 80.), t.at(-200., 110.)]);
    t.mods = Modifiers::NONE;
    assert_eq!((t.item(f.id).x, t.item(f.id).y), (-200., -150.));
    assert_eq!((t.item(inner).x, t.item(inner).y), (-150., -50.));
    assert_eq!((t.item(outer).x, t.item(outer).y), (300., 0.), "outside the frame stays");
    t.key(Key::Z, CMD);
    assert_eq!((t.item(f.id).x, t.item(inner).x), (-300., -250.));

    // A click inside a frame's empty space is paper: it selects nothing.
    t.app.ed.selected = vec![inner];
    t.click(t.at(0., 100.));
    assert!(t.app.ed.selected.is_empty(), "{:?}", t.app.ed.selected);

    // Dropping an item in adopts it; dragging it out releases it.
    t.mods = CMD;
    t.drag(&[t.at(350., 40.), t.at(100., 40.), t.at(-150., 40.)]);
    t.mods = Modifiers::NONE;
    assert_eq!(frame::owners(&t.app.data.items).get(&outer), Some(&f.id));
    t.mods = CMD;
    t.drag(&[t.at(-150., 40.), t.at(200., 40.), t.at(450., 40.)]);
    t.mods = Modifiers::NONE;
    assert_eq!(frame::owners(&t.app.data.items).get(&outer), None);

    // Frame selection wraps the selection with padding, nested in the outer frame.
    t.app.ed.selected = vec![inner];
    t.key(Key::F, Modifiers { alt: true, ..CMD });
    let nest = t.app.ed.selected[0];
    assert_eq!(t.item(nest).kind, FRAME);
    assert_eq!(t.item(nest).rect(), t.item(inner).rect().expand(frame::PADDING));
    assert_eq!(t.item(nest).label, "Frame 2", "the next free number");
    let owners = frame::owners(&t.app.data.items);
    assert_eq!((owners.get(&inner), owners.get(&nest)), (Some(&nest), Some(&f.id)));
    // Moving the outer frame carries the nested frame and what is in it.
    t.app.ed.selected = vec![f.id];
    t.key(Key::ArrowRight, Modifiers { shift: true, ..Modifiers::NONE });
    assert_eq!((t.item(f.id).x, t.item(nest).x, t.item(inner).x), (-290., -288., -240.));
    // Undo removes the nudge, then the nested frame.
    t.key(Key::Z, CMD);
    t.key(Key::Z, CMD);
    assert!(!t.app.data.items.iter().any(|o| o.id == nest));
    assert_eq!(t.item(inner).x, -250.);

    // Deleting a frame keeps what is inside it.
    t.app.ed.selected = vec![f.id];
    t.key(Key::Delete, Modifiers::NONE);
    assert!(!t.app.data.items.iter().any(|o| o.id == f.id));
    assert!(t.app.data.items.iter().any(|o| o.id == inner));
    assert!(t.app.notice.contains("its item stays"), "{}", t.app.notice);
}

#[test]
fn find_cycles_matches_and_glides_to_each() {
    let ctx = Context::default();
    let r = rr(0., 0., 1220., 770.);
    let mut a = crate::test_app(&ctx);
    a.data.library.hidden = true;
    a.data.items.clear();
    a.data.links.clear();
    let mut fr = Item::new(1, FRAME, -600., -400., String::new());
    (fr.w, fr.h, fr.label) = (500., 280., "Checkout".into());
    let mut note = Item::new(2, NOTE, -400., -100., String::new());
    note.body = "Review the CHECKOUT flow".into();
    let mut text = Item::new(3, TEXT, 300., 200., String::new());
    text.body = "checkout button".into();
    let mut other = Item::new(4, TEXT, 0., 0., String::new());
    other.body = "unrelated".into();
    a.data.items = vec![fr, note, text, other];
    a.data.next = 5;
    a.ed.selected = vec![4];
    crate::test_frame(&ctx, &mut a, r, vec![]);
    let ctrl_f = |m: Modifiers| {
        [true, false].map(|pressed| Event::Key { key: Key::F, physical_key: None, pressed, repeat: false, modifiers: m }).to_vec()
    };
    crate::test_frame(&ctx, &mut a, r, ctrl_f(CMD));
    crate::test_frame(&ctx, &mut a, r, vec![]);
    assert!(a.ed.find.open && ctx.memory(|m| m.has_focus(Id::new("find-field"))));
    crate::test_frame(&ctx, &mut a, r, vec![Event::Text("checkout".into())]);
    crate::test_frame(&ctx, &mut a, r, vec![]);
    let list = find::matches(&a.data.items, &a.data.links, &a.ed.find.query);
    let order: Vec<find::Target> = list.iter().map(|m| m.target).collect();
    use find::Target::Item as It;
    assert_eq!(order, vec![It(1), It(2), It(3)], "frame title, note body, text; reading order, any case");
    let aimed = |a: &App, i: usize| {
        let (pan, z) = a.ed.goal.expect("a camera goal");
        ((-pan / z).to_pos2() - list[i].view.center()).length() < 1.
    };
    assert_eq!(a.ed.find.current, Some(It(1)));
    assert!(aimed(&a, 0), "typing glides to the first match");
    let enter = |m: Modifiers| {
        [true, false].map(|pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: m }).to_vec()
    };
    crate::test_frame(&ctx, &mut a, r, enter(Modifiers::NONE));
    assert_eq!(a.ed.find.current, Some(It(2)));
    assert!(aimed(&a, 1));
    crate::test_frame(&ctx, &mut a, r, enter(Modifiers::NONE));
    crate::test_frame(&ctx, &mut a, r, enter(Modifiers::NONE));
    assert_eq!(a.ed.find.current, Some(It(1)), "wraps around");
    crate::test_frame(&ctx, &mut a, r, enter(Modifiers::SHIFT));
    assert_eq!(a.ed.find.current, Some(It(3)), "Shift+Enter goes back");
    assert!(aimed(&a, 2));
    assert!(ctx.memory(|m| m.has_focus(Id::new("find-field"))), "the field keeps focus while cycling");
    // No matches says so; Escape closes the bar and nothing else.
    a.ed.find.query = "zebra".into();
    crate::test_frame(&ctx, &mut a, r, vec![]);
    assert!(find::matches(&a.data.items, &a.data.links, "zebra").is_empty());
    let esc = [true, false].map(|pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }).to_vec();
    crate::test_frame(&ctx, &mut a, r, esc);
    crate::test_frame(&ctx, &mut a, r, vec![]);
    assert!(!a.ed.find.open);
    assert_eq!(a.ed.selected, vec![4], "Escape only closed the find bar");
}
