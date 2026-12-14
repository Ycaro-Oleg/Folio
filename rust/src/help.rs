//! Keyboard shortcut sheet, opened with ? or F1 (or from the palette and Settings).
use super::*;
use theme::Btn;

/// Sheet content: (section, [(action, keys)]). Keys use `+` between keycaps.
/// Canvas tool keys come from the canvas agent's plan; keep this table in sync with canvas.rs.
pub(crate) const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Tools",
        &[
            ("Select", "V"),
            ("Hand", "H"),
            ("Pen", "P"),
            ("Eraser", "E"),
            ("Link", "L"),
            ("Rectangle", "R"),
            ("Ellipse", "O"),
            ("Arrow", "A"),
            ("Text", "T"),
        ],
    ),
    ("Create", &[("New note", "N"), ("New sketch", "S"), ("Paste image", "Ctrl+V")]),
    (
        "Edit",
        &[
            ("Undo", "Ctrl+Z"),
            ("Redo", "Ctrl+Y"),
            ("Duplicate", "Ctrl+D"),
            ("Lock, unlock", "Shift+L"),
            ("Cancel, deselect", "Esc"),
        ],
    ),
    (
        "View",
        &[
            ("Fit board", "Shift+1"),
            ("Zoom to selection", "Shift+2"),
            ("Zoom", "Scroll"),
            ("Pan", "Drag"),
        ],
    ),
    (
        "Folio",
        &[
            ("Command palette", "Ctrl+K"),
            ("In a terminal", "Ctrl+Shift+P"),
            ("Shortcuts", "?"),
            ("From anywhere", "F1"),
        ],
    ),
];
/// Sections shown in each of the three columns.
const COLUMNS: [&[usize]; 3] = [&[0], &[1, 2], &[3, 4]];
const ROW: f32 = 30.;

impl App {
    pub(crate) fn help_ui(&mut self, ctx: &Context, r: Rect) {
        let open = self.ux.help && self.dialog.is_none();
        let th = t();
        let veil = motion::fade(ctx, Id::new("help-veil"), open, if open { 0.16 } else { 0.12 });
        if veil > 0. {
            ctx.layer_painter(LayerId::new(Order::Middle, Id::new("help-veil")))
                .rect_filled(r, 0, fade(th.veil, 0.85 * veil));
        }
        let col_w = ((r.width() - 48. - 56. - 48.) / 3.).min(214.);
        let col_h = |c: &[usize]| {
            c.iter()
                .map(|&s| 30. + SHORTCUTS[s].1.len() as f32 * ROW)
                .sum::<f32>()
                + 14. * c.len().saturating_sub(1) as f32
        };
        let body = COLUMNS.iter().map(|c| col_h(c)).fold(0., f32::max);
        let w = col_w * 3. + 48. + 56.;
        let h = 92. + body + 30.;
        let rect = Rect::from_center_size(r.center(), vec2(w, h));
        if open {
            if ctx.input(|i| i.pointer.any_pressed())
                && ctx.pointer_interact_pos().is_some_and(|q| !rect.contains(q))
            {
                self.ux.help = false;
            }
            let mut close = false;
            Area::new(Id::new("help"))
                .order(Order::Foreground)
                .fixed_pos(rect.min)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    let p = ui.painter().clone();
                    elevated(&p, rect, 20, th.raised, th.line_soft, 3);
                    let badge = Rect::from_min_size(rect.min + vec2(28., 24.), vec2(40., 40.));
                    p.rect_filled(badge, 12, th.accent_soft);
                    icon(&p, badge.center(), "keyboard", 19., th.accent);
                    text(&p, pos2(badge.right() + 14., badge.top() + 12.), "Keyboard shortcuts", 18., th.ink, true);
                    let sub = label(
                        &p,
                        pos2(badge.right() + 14., badge.top() + 32.),
                        Align2::LEFT_CENTER,
                        "Press",
                        13.,
                        th.muted,
                        false,
                    );
                    let k1 = keycap(&p, pos2(sub.right() + 6., sub.center().y), "?", &th);
                    let or = label(&p, pos2(k1.right() + 6., sub.center().y), Align2::LEFT_CENTER, "or", 13., th.muted, false);
                    let k2 = keycap(&p, pos2(or.right() + 6., sub.center().y), "F1", &th);
                    label(
                        &p,
                        pos2(k2.right() + 6., sub.center().y),
                        Align2::LEFT_CENTER,
                        "anytime.",
                        13.,
                        th.muted,
                        false,
                    );
                    close = Btn::icon("x")
                        .tip("Close")
                        .key("Esc")
                        .radius(10)
                        .sizes(16., 13.)
                        .show(ui, Rect::from_min_size(rect.right_top() + vec2(-52., 18.), vec2(36., 36.)))
                        .clicked();
                    p.line_segment(
                        [rect.left_top() + vec2(0., 82.), rect.right_top() + vec2(0., 82.)],
                        (1., th.line_soft),
                    );
                    for (c, sections) in COLUMNS.iter().enumerate() {
                        let x = rect.left() + 28. + c as f32 * (col_w + 24.);
                        let mut y = rect.top() + 100.;
                        for &s in sections.iter() {
                            let (name, rows) = SHORTCUTS[s];
                            label(&p, pos2(x, y + 6.), Align2::LEFT_CENTER, &name.to_uppercase(), 11., th.faint, true);
                            y += 30.;
                            for (what, k) in rows.iter() {
                                let cy = y + ROW / 2. - 3.;
                                text(&p, pos2(x, cy), what, 13.5, th.ink, false);
                                keys(&p, pos2(x + col_w, cy), &split_keys(k), &th);
                                y += ROW;
                            }
                            y += 14.;
                        }
                        if c > 0 {
                            let lx = x - 12.;
                            p.line_segment(
                                [pos2(lx, rect.top() + 100.), pos2(lx, rect.bottom() - 26.)],
                                (1., th.line_soft),
                            );
                        }
                    }
                });
            if close {
                self.ux.help = false;
            }
        }
        let mut fx = std::mem::take(&mut self.ux.help_fx);
        fx.run(ctx, "help-fx", open, rect.center(), &[LayerId::new(Order::Foreground, Id::new("help"))], 0.96, 0.16, 0.12);
        self.ux.help_fx = fx;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sheet_lists_every_section_once() {
        let mut seen: Vec<usize> = COLUMNS.iter().flat_map(|c| c.iter().copied()).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..SHORTCUTS.len()).collect::<Vec<_>>());
        for k in ["V", "H", "P", "E", "L", "R", "O", "A", "T", "N", "S"] {
            assert!(
                SHORTCUTS.iter().any(|(_, rows)| rows.iter().any(|(_, key)| *key == k)),
                "missing {k}"
            );
        }
    }
}
