//! The `ink` capture: a whiteboard that shows tapered colored ink, a highlighter, shapes
//! with labels, arrows, a text title, a sketch sheet, a selection with handles and an
//! alignment guide, all built from the same items and code paths as a real board.
use super::*;

/// Hand-like samples along `f` (t in 0..1): slow at both ends and faster in the middle,
/// the way a pen moves, so velocity thinning and tapering show.
fn hand(n: usize, f: impl Fn(f32) -> Pos2) -> Vec<[f32; 2]> {
    (0..=n)
        .map(|i| {
            let s = i as f32 / n as f32;
            f(s * s * (3. - 2. * s)).into()
        })
        .collect()
}
fn pen(color: u8, size: u8) -> Pen {
    Pen {
        color,
        size,
        marker: false,
    }
}
impl App {
    pub(crate) fn ink_scene(&mut self) {
        let folder = self.data.folder.clone();
        self.data.library.hidden = true;
        self.data.library.project = "Onboarding flow".into();
        self.data.items.clear();
        self.data.links.clear();
        let mut id = 0;
        let mut next = |k: usize, x: f32, y: f32| {
            id += 1;
            Item::new(id, k, x, y, folder.clone())
        };
        let mut items = vec![];

        // Title with an ochre highlighter swipe under its lower half.
        let mut title = next(TEXT, -560., -330.);
        title.body = "Onboarding flow".into();
        title.pen = pen(0, 2);
        items.push(title);
        let mut swipe = next(DRAWING, 0., 0.);
        swipe.push_stroke(
            hand(26, |t| pos2(-552. + 300. * t, -300. + 3. * (t * 3.1).sin())),
            Pen {
                color: 2,
                size: 1,
                marker: true,
            },
        );
        swipe.wrap();
        items.push(swipe);

        // The flow: three tinted steps and a solid goal, joined by arrows.
        let steps = [
            ("Sign up", -560., 200., 4u8),
            ("Pick a workspace", -275., 220., 3),
            ("Invite your team", 30., 200., 5),
        ];
        let mut boxes = vec![];
        for (label, x, w, color) in steps {
            let mut o = next(RECT, x, -190.);
            o.w = w;
            o.h = 112.;
            o.body = label.into();
            o.pen = pen(color, 1);
            o.fill = 1;
            boxes.push(o.rect());
            items.push(o);
        }
        let mut goal = next(ELLIPSE, 300., 16.);
        goal.w = 170.;
        goal.h = 132.;
        goal.body = "Ready!".into();
        goal.pen = pen(3, 1);
        goal.fill = 2;
        boxes.push(goal.rect());
        items.push(goal);
        for w in boxes[..3].windows(2) {
            let mut a = next(ARROW, 0., 0.);
            a.pen = pen(0, 1);
            a.set_ends(w[0].right_center() + vec2(14., 0.), w[1].left_center() - vec2(14., 0.));
            items.push(a);
        }
        let mut down = next(ARROW, 0., 0.);
        down.pen = pen(0, 1);
        down.set_ends(boxes[2].center_bottom() + vec2(30., 14.), boxes[3].left_top() + vec2(18., 12.));
        items.push(down);

        // Hand annotations: a vermilion loop around the goal, an indigo wave, a star.
        let mut notes = next(DRAWING, 0., 0.);
        let c = boxes[3].center();
        notes.push_stroke(
            hand(64, |t| {
                let a = -2.2 + t * std::f32::consts::TAU * 1.08;
                let r = 1. + 0.05 * (t * 9.).sin();
                c + vec2(a.cos() * 118. * r, a.sin() * 92. * r) + vec2(t * 8., -t * 6.)
            }),
            pen(1, 1),
        );
        let under = boxes[1];
        notes.push_stroke(
            hand(40, |t| {
                pos2(
                    under.left() + 18. + (under.width() - 36.) * t,
                    under.bottom() + 22. + 5. * (t * 18.).sin(),
                )
            }),
            pen(4, 1),
        );
        notes.wrap();
        items.push(notes);
        let mut star = next(DRAWING, 0., 0.);
        let s0 = pos2(560., -40.);
        let pts: Vec<Pos2> = (0..=5)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU * 2. / 5.;
                s0 + vec2(a.cos(), a.sin()) * 26.
            })
            .collect();
        let mut line = vec![];
        for w in pts.windows(2) {
            line.extend(hand(7, |t| w[0] + (w[1] - w[0]) * t).into_iter().skip(if line.is_empty() { 0 } else { 1 }));
        }
        star.push_stroke(line, pen(5, 0));
        star.wrap();
        items.push(star);

        // A sketch sheet with a wireframe, and a sticky note.
        let mut sheet = next(SKETCH, -560., 0.);
        sheet.w = 330.;
        sheet.h = 288.;
        let rounded = |x: f32, y: f32, w: f32, h: f32, r: f32| {
            let mut out = vec![];
            let corners = [
                (pos2(x + w - r, y + r), -90f32),
                (pos2(x + w - r, y + h - r), 0.),
                (pos2(x + r, y + h - r), 90.),
                (pos2(x + r, y + r), 180.),
            ];
            for (c, a0) in corners {
                for k in 0..=6 {
                    let a = (a0 + 15. * k as f32).to_radians();
                    out.push(c + vec2(a.cos(), a.sin()) * r);
                }
            }
            out.push(out[0] + vec2(0., 1.));
            out
        };
        let phone = rounded(26., 14., 128., 226., 18.);
        let mut traced = vec![];
        for w in phone.windows(2) {
            let n = (w[0].distance(w[1]) / 6.).ceil().max(1.) as usize;
            traced.extend(hand(n, |t| w[0] + (w[1] - w[0]) * t).into_iter().skip(1));
        }
        sheet.push_stroke(traced, pen(0, 1));
        for (y, len) in [(52., 70.), (66., 46.)] {
            sheet.push_stroke(hand(12, |t| pos2(44. + len * t, y + (t * 6.).sin())), pen(0, 0));
        }
        for y in [96., 132.] {
            sheet.push_stroke(
                hand(30, |t| {
                    let p = rounded(42., y, 96., 24., 6.);
                    let f = t * (p.len() - 1) as f32;
                    let i = (f as usize).min(p.len() - 2);
                    p[i] + (p[i + 1] - p[i]) * (f - i as f32)
                }),
                pen(4, 0),
            );
        }
        sheet.push_stroke(
            hand(24, |t| pos2(50. + 80. * t, 186. + 1.5 * (t * 3.).sin())),
            Pen {
                color: 1,
                size: 2,
                marker: true,
            },
        );
        sheet.push_stroke(hand(14, |t| pos2(70. + 40. * t, 186.)), pen(1, 1));
        for (x, y) in [(200., 40.), (200., 72.)] {
            sheet.push_stroke(hand(16, |t| pos2(x + 100. * t, y + 2. * (t * 5.).sin())), pen(0, 0));
        }
        sheet.push_stroke(hand(22, |t| pos2(196. + 56. * t, 150. - 40. * t * (1. - t) * 4.)), pen(3, 1));
        items.push(sheet);
        let mut note = next(NOTE, -150., 30.);
        note.w = 270.;
        note.h = 176.;
        note.body = "Keep sign-up to one screen. The workspace step can be skipped and finished later.".into();
        items.push(note);
        let mut tip = next(TEXT, 300., 196.);
        tip.body = "Ship by Friday".into();
        tip.pen = pen(1, 1);
        items.push(tip);
        let mut link = next(ARROW, 0., 0.);
        link.pen = pen(1, 0);
        link.fill = 0;
        link.set_ends(pos2(-140., 16.), pos2(-250., -66.));
        items.push(link);

        // "Invite your team" is mid-drag: selected, with its top edge snapped to the row.
        let moving = items.iter().position(|o| o.body == "Invite your team").unwrap();
        let others: Vec<Rect> = items
            .iter()
            .enumerate()
            .filter(|(i, o)| *i != moving && o.kind == RECT)
            .map(|(_, o)| o.rect())
            .collect();
        let held = items[moving].rect().translate(vec2(0., 3.));
        let (adj, guides) = selection::snap(held, &others, selection::SNAP);
        items[moving].y = held.min.y + adj.y;
        self.ed.selected = vec![items[moving].id];
        self.ed.guides = guides;
        self.data.items = items;
        self.data.next = id + 1;
    }

    /// The `connect` captures: cards and shapes joined by arrows bound to them (straight and
    /// curved, one labeled), Folio links with a label, and either a multi-selection with its
    /// toolbar (`connect`) or a selected link with its toolbar (`connect-link`).
    pub(crate) fn connect_scene(&mut self, ctx: &Context) {
        let folder = self.data.folder.clone();
        self.data.library.hidden = true;
        self.data.library.project = "Checkout flow".into();
        self.data.items.clear();
        self.data.links.clear();
        let card = |id: u64, k: usize, x: f32, y: f32, w: f32, h: f32| {
            let mut o = Item::new(id, k, x, y, folder.clone());
            (o.w, o.h) = (w, h);
            o
        };
        let mut note = card(1, NOTE, -640., -290., 260., 160.);
        note.body = "One screen checkout. Keep the cart summary visible while paying.".into();
        let mut image = card(2, IMAGE, -640., -20., 260., 200.);
        image.body = "Reference.png".into();
        // Run `paper` first; a missing capture shows as unavailable.
        if let Ok(img) = image::open(Path::new(crate::terminal::root()).join("build/paper.png")) {
            self.lib.images.insert(2, context::texture(ctx, img));
        }
        let mut sheet = card(3, SKETCH, -200., -320., 300., 220.);
        let frame = [(20., 14.), (130., 14.), (130., 180.), (20., 180.), (20., 14.)];
        let line = |a: (f32, f32), b: (f32, f32), n: usize| hand(n, |t| pos2(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t + 1.2 * (t * 5.).sin()));
        for w in frame.windows(2) {
            sheet.push_stroke(line(w[0], w[1], 10), pen(0, 1));
        }
        for (y, len) in [(40., 80.), (56., 52.)] {
            sheet.push_stroke(line((34., y), (34. + len, y), 10), pen(0, 0));
        }
        sheet.push_stroke(line((34., 140.), (116., 140.), 12), Pen { color: 3, size: 2, marker: true });
        sheet.push_stroke(line((48., 140.), (102., 140.), 8), pen(3, 1));
        for y in [36., 70.] {
            sheet.push_stroke(line((170., y), (280., y), 12), pen(0, 0));
        }
        sheet.push_stroke(line((170., 110.), (250., 110.), 10), pen(4, 1));
        let mut items = vec![note, image, sheet];

        let shape = |id: u64, k: usize, x: f32, y: f32, w: f32, h: f32, body: &str, color: u8| {
            let mut o = Item::new(id, k, x, y, String::new());
            (o.w, o.h) = (w, h);
            o.body = body.into();
            o.pen = pen(color, 1);
            o.fill = 1;
            o
        };
        items.push(shape(4, RECT, -280., 40., 150., 86., "Cart", 4));
        items.push(shape(5, RECT, -40., 40., 150., 86., "Shipping", 4));
        items.push(shape(6, RECT, 200., 40., 150., 86., "Payment", 4));
        let mut paid = shape(7, ELLIPSE, 430., 28., 150., 110., "Paid", 3);
        paid.fill = 2;
        items.push(paid);
        let bind = |to: u64| Some(Bind { to, at: [0.5, 0.5], precise: false });
        let arrow = |id: u64, a: u64, b: u64, route: u8, body: &str| {
            let mut o = Item::new(id, ARROW, 0., 0., String::new());
            o.pen = pen(0, 1);
            o.route = route;
            o.binds = [bind(a), bind(b)];
            o.body = body.into();
            o.set_ends(pos2(0., 0.), pos2(100., 0.));
            o
        };
        items.push(arrow(8, 2, 4, 1, ""));
        items.push(arrow(9, 4, 5, 0, ""));
        items.push(arrow(10, 5, 6, 0, ""));
        items.push(arrow(11, 6, 7, 0, ""));
        let mut proto = arrow(12, 4, 3, 1, "prototype");
        proto.pen = pen(1, 1);
        items.push(proto);
        self.data.items = items;
        self.data.links = vec![(1, 2), (1, 3)];
        links::set_label(&mut self.data.items, (1, 3), "wireframe");
        links::set_label(&mut self.data.items, (1, 2), "reference");
        links::settle(&mut self.data.items);
        self.data.next = 13;
        if self.shot.starts_with("connect-link") {
            self.ed.link = Some((1, 3));
        } else if self.shot.starts_with("connect-edit") {
            // One bound, curved arrow: filled end handles and the route row in the style panel.
            self.ed.selected = vec![12];
        } else {
            // A group with one locked item: it shows its lock and stays out of group edits.
            if let Some(paid) = self.data.items.iter_mut().find(|o| o.id == 7) {
                paid.locked = true;
            }
            self.ed.selected = vec![5, 6, 7];
        }
    }
}
