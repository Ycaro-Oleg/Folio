//! Empty-board onboarding: three calm steps (draw anywhere, add an agent, link them), and
//! the one-time "What's new in 2.0" card shown after upgrading.
//! The welcome card shows whenever the board has no items; steps completed once in any
//! project show a check.
use super::*;
use chrome::Act;
use theme::{Btn, Tone};

/// Progress of one stage of the illustration: 0 before `from`, 1 after `to`, eased between.
fn stage(t: f32, from: f32, to: f32) -> f32 {
    motion::ease_in_out_cubic(((t - from) / (to - from)).clamp(0., 1.))
}
/// Draws the first `k` of a polyline (by point count).
fn partial(p: &Painter, pts: &[Pos2], k: f32, stroke: Stroke) {
    if k <= 0. || pts.len() < 2 {
        return;
    }
    let n = (((pts.len() - 1) as f32 * k).round() as usize).clamp(1, pts.len() - 1);
    p.add(Shape::line(pts[..=n].to_vec(), stroke));
}

/// What 2.0 adds, for the "What's new" card: (icon, title, detail).
pub(crate) const NEWS: [(&str, &str, &str); 4] = [
    ("pen-line", "Draw anywhere", "Pen, shapes, arrows and text right on the board."),
    ("waypoints", "Link drawings to agents", "Link a sketch and an agent builds from it."),
    ("command", "Every command in Ctrl+K", "Tools, export, import, theme and more, by name."),
    ("type", "Interface scale", "90% to 125% in Settings, or Ctrl+= and Ctrl+-."),
];

impl App {
    pub(crate) fn welcome(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        // "What's new" goes first; the welcome follows once it is dismissed.
        let empty = self.data.items.is_empty() && !self.ux.whats_new;
        let k = motion::fade(ctx, Id::new("welcome"), empty, 0.26);
        let born_id = Id::new("welcome-born");
        let now = ctx.input(|i| i.time);
        if !empty {
            ctx.data_mut(|d| d.remove::<f64>(born_id));
            return;
        }
        let born = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(born_id, || now));
        let th = t();
        let view = self.viewport(r);
        let dock = self.dock_rect(r);
        // Below the zoom pill and above the dock; short windows drop the illustration.
        let area = Rect::from_min_max(pos2(view.left(), TOPBAR + 58.), pos2(view.right(), dock.top() - 10.));
        let w = (area.width() - 40.).min(500.);
        let art_h = if area.height() >= 440. { 102. } else { 0. };
        let h = 322. + art_h;
        let card = Rect::from_center_size(area.center() + vec2(0., (1. - k) * 12.), vec2(w, h));
        let mut p = ui.painter().clone();
        p.multiply_opacity(k);
        elevated(&p, card, 20, th.raised, th.line_soft, 2);
        if art_h > 0. {
            let art = Rect::from_min_max(card.min + vec2(10., 10.), pos2(card.right() - 10., card.top() + 10. + art_h));
            let reduced = motion::reduced_motion(ctx);
            let t = if reduced { 1. } else { ((now - born - 0.15) / 1.4) as f32 };
            if t < 1. {
                ctx.request_repaint();
            }
            self.welcome_art(&p, art, t.clamp(0., 1.), &th);
        }
        // Headline.
        let ty = card.top() + 10. + art_h + if art_h > 0. { 30. } else { 26. };
        label(&p, pos2(card.center().x, ty), Align2::CENTER_CENTER, "Start your board", 19., th.ink, true);
        label(
            &p,
            pos2(card.center().x, ty + 24.),
            Align2::CENTER_CENTER,
            "Draw what you mean, then link it to the agent that builds it.",
            13.5,
            th.muted,
            false,
        );
        // Steps.
        let steps = self.ux.prefs.steps;
        let first_open = steps.iter().position(|d| !d).unwrap_or(3);
        let rows = [
            ("Draw anywhere", "Pen, shapes, text or a screenshot."),
            ("Add an agent", "Claude Code, Codex, Gemini or a shell."),
            ("Link them", "Drag from a drawing to the agent."),
        ];
        let top = ty + 52.;
        let mut action = None;
        for (i, (title, desc)) in rows.iter().enumerate() {
            let rk = ((k - i as f32 * 0.12) / 0.76).clamp(0., 1.);
            let row = Rect::from_min_size(
                pos2(card.left() + 22., top + i as f32 * 58. + (1. - rk) * 8.),
                vec2(card.width() - 44., 58.),
            );
            let mut rp = p.clone();
            rp.multiply_opacity(rk);
            if i > 0 {
                rp.line_segment([row.left_top(), row.right_top()], (1., th.line_soft));
            }
            let badge = pos2(row.left() + 14., row.center().y);
            let done = steps[i];
            if done {
                rp.circle_filled(badge, 13., th.accent);
                icon(&rp, badge, "check", 14., th.accent_ink);
            } else {
                rp.circle_filled(badge, 13., th.accent_soft);
                label(&rp, badge, Align2::CENTER_CENTER, &(i + 1).to_string(), 13., th.accent, true);
            }
            let tx = row.left() + 40.;
            label(&rp, pos2(tx, row.center().y - 9.), Align2::LEFT_CENTER, title, 14., th.ink, true);
            let desc_room = row.right() - tx - if i == 0 { 174. } else { 90. };
            let desc = chrome::fit_text(ctx, desc, 12.5, false, desc_room);
            label(&rp, pos2(tx, row.center().y + 10.), Align2::LEFT_CENTER, &desc, 12.5, th.muted, false);
            let tone = if i == first_open { Tone::Primary } else { Tone::Soft };
            let bh = 30.;
            let by = row.center().y - bh / 2.;
            let step_btn = |ui: &mut Ui, ic, name, tone, tip, hint, key, x: f32, bw: f32| {
                Btn::new(ic, name)
                    .tone(tone)
                    .tip(tip)
                    .hint(hint)
                    .key(key)
                    .radius(10)
                    .sizes(14., 13.)
                    .show(ui, rr(row.right() - x, by, bw, bh))
                    .clicked()
            };
            match i {
                0 => {
                    if step_btn(ui, "shapes", "Shapes", Tone::Soft, "Shapes", "Rectangle R, ellipse O, arrow A", "R", 84., 84.) {
                        action = Some(Act::Shapes);
                    }
                    if step_btn(ui, "pencil", "Pen", tone, "Pen", "Draw anywhere on the board", "P", 84. + 6. + 78., 78.) {
                        action = Some(Act::Tool(tools::PEN));
                    }
                }
                1 => {
                    if step_btn(ui, "square-terminal", "Agent", tone, "New terminal", "Claude Code, Codex, Gemini or a shell", "", 84., 84.) {
                        action = Some(Act::Agent);
                    }
                }
                _ => {
                    if step_btn(ui, "waypoints", "Link", tone, "Link tool", "Drag from a drawing to an agent", "L", 84., 84.) {
                        action = Some(Act::Tool(tools::LINK));
                    }
                }
            }
        }
        // Footer hint: Ctrl K for every command · ? for shortcuts.
        let fy = card.bottom() - 28.;
        let a = "for every command";
        let b = "for shortcuts";
        let total = keys_width(ctx, &["Ctrl", "K"]) + 8. + measure(ctx, a, 12., false) + 22. + keys_width(ctx, &["?"]) + 8. + measure(ctx, b, 12., false);
        let mut x = card.center().x - total / 2.;
        let kr = keys(&p, pos2(x + keys_width(ctx, &["Ctrl", "K"]), fy), &["Ctrl", "K"], &th);
        x = kr.right() + 8.;
        let lr = label(&p, pos2(x, fy), Align2::LEFT_CENTER, a, 12., th.muted, false);
        p.circle_filled(pos2(lr.right() + 11., fy), 1.5, th.faint);
        x = lr.right() + 22.;
        let kr = keys(&p, pos2(x + keys_width(ctx, &["?"]), fy), &["?"], &th);
        label(&p, pos2(kr.right() + 8., fy), Align2::LEFT_CENTER, b, 12., th.muted, false);
        if let Some(a) = action {
            self.dock_action(a, ctx, r);
        }
    }
    /// The welcome illustration at progress `t` (1 = finished): a pen stroke drawn on the
    /// board, an arrow into a rectangle, then a link from the drawing into an agent terminal.
    fn welcome_art(&self, p: &Painter, art: Rect, t: f32, th: &theme::Theme) {
        p.rect_filled(art, 14, th.sunken);
        // The board's dot grid, faint.
        let clip = p.with_clip_rect(art.shrink(6.));
        let mut y = art.top() + 11.;
        while y < art.bottom() {
            let mut x = art.left() + 11.;
            while x < art.right() {
                clip.circle_filled(pos2(x, y), 0.9, th.dot);
                x += 18.;
            }
            y += 18.;
        }
        let c = art.center();
        let ink = Stroke::new(2.25_f32, th.ink);
        // 1. A pen stroke drawn straight on the board.
        let pen: Vec<Pos2> = (0..=40)
            .map(|i| {
                let x = i as f32 / 40.;
                c + vec2(-196. + x * 74., (x * 10.5).sin() * 8. * (1. - x * 0.4) - 4. + x * 6.)
            })
            .collect();
        partial(p, &pen, stage(t, 0., 0.38), ink);
        // 2. An arrow from the stroke into a rectangle.
        let k2 = stage(t, 0.3, 0.58);
        let rect = Rect::from_center_size(c + vec2(-38., 0.), vec2(78., 52.));
        if k2 > 0. {
            let a0 = c + vec2(-112., 2.);
            let a1 = pos2(rect.left() - 6., c.y);
            let tip = a0 + (a1 - a0) * k2;
            p.line_segment([a0, tip], Stroke::new(1.75_f32, th.ink));
            if k2 >= 1. {
                for n in [-1., 1.] {
                    p.line_segment([a1, a1 + vec2(-7., n * 5.)], Stroke::new(1.75_f32, th.ink));
                }
            }
            let r = Rect::from_center_size(rect.center(), rect.size() * (0.9 + 0.1 * k2));
            p.rect(r, 9, fade(th.raised, k2), Stroke::new(2.0_f32, fade(th.ink, k2)), StrokeKind::Inside);
            for (i, len) in [0.62f32, 0.38].iter().enumerate() {
                let y = r.top() + 18. + i as f32 * 12.;
                p.line_segment([pos2(r.left() + 12., y), pos2(r.left() + 12. + 52. * len, y)], (2., fade(th.faint, k2)));
            }
        }
        // 3. The agent terminal.
        let term = Rect::from_center_size(c + vec2(132., 0.), vec2(100., 66.));
        p.add(shadow(1).as_shape(term, 8));
        p.rect(term, 8, th.terminal, Stroke::new(1.0_f32, if th.dark { th.line } else { th.terminal }), StrokeKind::Inside);
        p.line_segment(
            [term.left_top() + vec2(8., 14.), term.right_top() + vec2(-8., 14.)],
            (1.5, workspace::TINT[0].gamma_multiply(1.6)),
        );
        // Terminal lines are light on the dark pane in both themes.
        let text = mix(th.terminal, Color32::WHITE, 0.55);
        for (i, len) in [0.62f32, 0.42, 0.7].iter().enumerate() {
            let y = term.top() + 26. + i as f32 * 10.;
            let col = if i == 2 { text } else { mix(th.terminal, Color32::WHITE, 0.3) };
            p.line_segment([pos2(term.left() + 10., y), pos2(term.left() + 10. + 76. * len, y)], (2.5, col));
        }
        p.circle_filled(term.right_top() + vec2(-12., 7.), 2.5, th.accent);
        // 4. The link draws itself from the drawing into the agent.
        let k3 = stage(t, 0.55, 1.);
        let a = rect.right_center() + vec2(4., 0.);
        let b = term.left_center() - vec2(6., 0.);
        let curve: Vec<Pos2> = (0..=40)
            .map(|i| {
                let s = i as f32 / 40.;
                let mid = (a.y + b.y) / 2. - 24.;
                let q = 1. - s;
                pos2(a.x + (b.x - a.x) * s, q * q * a.y + 2. * q * s * mid + s * s * b.y)
            })
            .collect();
        if k3 > 0. {
            let shown = ((curve.len() - 1) as f32 * k3).round() as usize;
            for seg in curve[..=shown].windows(2).step_by(2) {
                p.line_segment([seg[0], seg[1]], (2., th.accent));
            }
            p.circle_filled(a, 3.5, th.accent);
        }
        if k3 >= 1. {
            let dir = (b - curve[curve.len() - 3]).normalized();
            for n in [-1., 1.] {
                p.line_segment([b, b - dir * 8. + dir.rot90() * n * 5.], (2., th.accent));
            }
        }
    }

    /// Decides once per session whether to show "What's new": after an upgrade (the library
    /// already had boards) it shows once; a fresh install starts with the welcome card instead
    /// and marks the release as seen. Either way the release is saved as seen right away, so the
    /// card never returns on its own (the palette can reopen it).
    pub(crate) fn check_whats_new(&mut self) {
        if self.ux.prefs_path.is_none() || self.ux.prefs.seen == ux::RELEASE {
            return;
        }
        let upgrading = !self.data.items.is_empty() || !self.data.library.others.is_empty();
        self.ux.whats_new = upgrading;
        self.ux.prefs.seen = ux::RELEASE.into();
        self.ux.save();
    }
    pub(crate) fn dismiss_whats_new(&mut self) {
        self.ux.whats_new = false;
    }
    /// The "What's new in 2.0" card: top left of the board, under the top bar.
    pub(crate) fn whats_new_card(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let k = motion::fade(ctx, Id::new("whats-new"), self.ux.whats_new && self.dialog.is_none(), 0.2);
        if k <= 0. {
            return;
        }
        let th = t();
        let view = self.viewport(r);
        let w = 340.;
        let row_h = 46.;
        let h = 58. + NEWS.len() as f32 * row_h + 56.;
        let card = Rect::from_min_size(pos2(view.left() + 16., TOPBAR + 14.) + vec2(0., (1. - k) * -8.), vec2(w, h));
        let mut p = ui.painter().clone();
        p.multiply_opacity(k);
        // The card sits over the board: keep the pointer from reaching it.
        ui.interact(card, Id::new("whats-new-card"), Sense::click());
        elevated(&p, card, 16, th.raised, th.line_soft, 3);
        let pill = Rect::from_min_size(card.min + vec2(18., 18.), vec2(measure(ctx, "New in 2.0", 11.5, true) + 18., 22.));
        p.rect_filled(pill, 11, th.accent_soft);
        label(&p, pill.center(), Align2::CENTER_CENTER, "New in 2.0", 11.5, th.accent, true);
        label(&p, pos2(pill.right() + 10., pill.center().y), Align2::LEFT_CENTER, "What's new", 15., th.ink, true);
        let close = Btn::icon("x")
            .tip("Close")
            .key("Esc")
            .radius(9)
            .sizes(15., 13.)
            .id("whats-new-close")
            .show(ui, rr(card.right() - 42., card.top() + 12., 30., 30.));
        let mut y = card.top() + 58.;
        for (ic, title, detail) in NEWS {
            let b = Rect::from_center_size(pos2(card.left() + 34., y + row_h / 2.), vec2(32., 32.));
            p.rect_filled(b, 9, th.sunken);
            icon(&p, b.center(), ic, 16., th.accent);
            let tx = b.right() + 12.;
            label(&p, pos2(tx, y + row_h / 2. - 9.), Align2::LEFT_CENTER, title, 13.5, th.ink, true);
            let d = chrome::fit_text(ctx, detail, 12., false, card.right() - tx - 16.);
            label(&p, pos2(tx, y + row_h / 2. + 9.), Align2::LEFT_CENTER, &d, 12., th.muted, false);
            y += row_h;
        }
        let by = card.bottom() - 48.;
        let shortcuts = Btn::new("keyboard", "Shortcuts")
            .tone(Tone::Soft)
            .tip("Keyboard shortcuts")
            .key("?")
            .radius(10)
            .sizes(14., 13.)
            .id("whats-new-keys")
            .show(ui, rr(card.right() - 16. - 92. - 8. - 112., by, 112., 32.));
        let got = Btn::new("", "Got it")
            .tone(Tone::Primary)
            .radius(10)
            .sizes(14., 13.)
            .id("whats-new-ok")
            .show(ui, rr(card.right() - 16. - 92., by, 92., 32.));
        if shortcuts.clicked() {
            self.dismiss_whats_new();
            self.ux.help = true;
        }
        if got.clicked() || close.clicked() {
            self.dismiss_whats_new();
        }
    }
}
