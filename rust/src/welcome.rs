//! Empty-board onboarding: three calm steps (sketch or images, add an agent, link them).
//! Shown whenever the board has no items; steps completed once in any project show a check.
use super::*;
use chrome::Act;
use theme::{Btn, Tone};

impl App {
    pub(crate) fn welcome(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let empty = self.data.items.is_empty();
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
        // Illustration: a sketch and an image link into an agent terminal.
        let art = Rect::from_min_max(card.min + vec2(10., 10.), pos2(card.right() - 10., card.top() + 10. + art_h));
        let art_p = if art_h > 0. { p.clone() } else { p.with_clip_rect(Rect::NOTHING) };
        let p_main = p.clone();
        let p = art_p;
        p.rect_filled(art, 14, th.sunken);
        let reduced = motion::reduced_motion(ctx);
        let draw = if reduced {
            1.
        } else {
            motion::ease_in_out_cubic(((now - born - 0.2) / 0.8) as f32)
        };
        if draw < 1. {
            ctx.request_repaint();
        }
        let c = art.center();
        let image = Rect::from_center_size(c + vec2(-142., 12.), vec2(66., 46.));
        p.add(shadow(0).as_shape(image, 6));
        p.rect(image, 6, th.info_soft, Stroke::new(1.0_f32, th.line), StrokeKind::Inside);
        icon(&p, image.center(), "image", 18., th.info);
        let sheet = Rect::from_center_size(c + vec2(-70., -6.), vec2(84., 58.));
        p.add(shadow(0).as_shape(sheet, 7));
        p.rect(sheet, 7, th.sheet, Stroke::new(1.0_f32, th.line), StrokeKind::Inside);
        let squiggle: Vec<Pos2> = (0..=24)
            .map(|i| {
                let x = i as f32 / 24.;
                sheet.left_center() + vec2(14. + x * 56., (x * 9.).sin() * 7. - 2.)
            })
            .collect();
        p.add(Shape::line(squiggle, Stroke::new(2.0_f32, th.sheet_ink)));
        let term = Rect::from_center_size(c + vec2(96., 0.), vec2(96., 64.));
        p.add(shadow(1).as_shape(term, 8));
        p.rect(term, 8, th.terminal, Stroke::new(1.0_f32, if th.dark { th.line } else { th.terminal }), StrokeKind::Inside);
        p.line_segment(
            [term.left_top() + vec2(8., 14.), term.right_top() + vec2(-8., 14.)],
            (1.5, workspace::TINT[0].gamma_multiply(1.6)),
        );
        for (i, len) in [0.62f32, 0.42, 0.7].iter().enumerate() {
            let y = term.top() + 26. + i as f32 * 10.;
            p.line_segment(
                [pos2(term.left() + 10., y), pos2(term.left() + 10. + 74. * len, y)],
                (2.5, Color32::from_gray(if i == 2 { 150 } else { 96 })),
            );
        }
        p.circle_filled(term.right_top() + vec2(-12., 7.), 2.5, th.accent);
        // The link draws itself once.
        let a = sheet.right_center() + vec2(4., 0.);
        let b = term.left_center() - vec2(6., 0.);
        let curve: Vec<Pos2> = (0..=40)
            .map(|i| {
                let t = i as f32 / 40.;
                let mid = (a.y + b.y) / 2. - 22.;
                let q = 1. - t;
                pos2(
                    a.x + (b.x - a.x) * t,
                    q * q * a.y + 2. * q * t * mid + t * t * b.y,
                )
            })
            .collect();
        let shown = ((curve.len() - 1) as f32 * draw).round() as usize;
        for seg in curve[..=shown].windows(2).step_by(2) {
            p.line_segment([seg[0], seg[1]], (2., th.accent));
        }
        p.circle_filled(a, 3.5, th.accent);
        if draw >= 1. {
            let dir = (b - curve[curve.len() - 3]).normalized();
            for n in [-1., 1.] {
                p.line_segment([b, b - dir * 8. + dir.rot90() * n * 5.], (2., th.accent));
            }
        }
        let p = p_main;
        // Headline.
        let ty = art.bottom() + if art_h > 0. { 30. } else { 26. };
        label(&p, pos2(card.center().x, ty), Align2::CENTER_CENTER, "Start your board", 19., th.ink, true);
        label(
            &p,
            pos2(card.center().x, ty + 24.),
            Align2::CENTER_CENTER,
            "Folio links what you draw to the agents that build it.",
            13.5,
            th.muted,
            false,
        );
        // Steps.
        let steps = self.ux.prefs.steps;
        let first_open = steps.iter().position(|d| !d).unwrap_or(3);
        let rows = [
            ("Sketch or drop images", "Draw a prototype or paste a screenshot."),
            ("Add an agent", "Claude Code, Codex, Gemini or a shell."),
            ("Link them", "Pick a sketch, then the agent that builds it."),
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
            let desc_room = row.right() - tx - if i == 0 { 168. } else { 84. };
            let desc = chrome::fit_text(ctx, desc, 12.5, false, desc_room);
            label(&rp, pos2(tx, row.center().y + 10.), Align2::LEFT_CENTER, &desc, 12.5, th.muted, false);
            let tone = if i == first_open { Tone::Primary } else { Tone::Soft };
            let bh = 30.;
            let by = row.center().y - bh / 2.;
            match i {
                0 => {
                    if Btn::new("image-plus", "Images")
                        .tone(Tone::Soft)
                        .tip("Import images")
                        .hint("Or drop files on the board")
                        .radius(10)
                        .sizes(14., 13.)
                        .show(ui, rr(row.right() - 82., by, 82., bh))
                        .clicked()
                    {
                        action = Some(Act::Import);
                    }
                    if Btn::new("pencil", "Sketch")
                        .tone(tone)
                        .tip("New sketch")
                        .key("S")
                        .radius(10)
                        .sizes(14., 13.)
                        .show(ui, rr(row.right() - 82. - 6. - 80., by, 80., bh))
                        .clicked()
                    {
                        action = Some(Act::Add(SKETCH));
                    }
                }
                1 => {
                    if Btn::new("square-terminal", "Agent")
                        .tone(tone)
                        .tip("New terminal")
                        .hint("Claude Code, Codex, Gemini or a shell")
                        .radius(10)
                        .sizes(14., 13.)
                        .show(ui, rr(row.right() - 82., by, 82., bh))
                        .clicked()
                    {
                        action = Some(Act::Agent);
                    }
                }
                _ => {
                    let kr = keys(&rp, row.right_center() - vec2(4., 0.), &["L"], &th);
                    label(&rp, pos2(kr.left() - 8., row.center().y), Align2::RIGHT_CENTER, "Link tool", 12., th.faint, false);
                }
            }
        }
        // Footer hint.
        let fy = card.bottom() - 28.;
        let hint_w = measure(ctx, "for every command", 12., false);
        let total = keys_width(ctx, &["Ctrl", "K"]) + 8. + hint_w;
        let x0 = card.center().x - total / 2.;
        let kr = keys(&p, pos2(x0 + keys_width(ctx, &["Ctrl", "K"]), fy), &["Ctrl", "K"], &th);
        label(&p, pos2(kr.right() + 8., fy), Align2::LEFT_CENTER, "for every command", 12., th.muted, false);
        if let Some(a) = action {
            self.dock_action(a, ctx, r);
        }
    }
}
