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
}
