//! Keyboard shortcut sheet, opened with ? or F1 (or from the palette and Settings).
//!
//! Every row is a shortcut that works today: the board's keys live in tools.rs `shortcuts`,
//! the app's in ux.rs `ux_shortcuts` and library.rs `keys`. The test at the bottom presses each
//! listed key in a real egui frame and checks its effect, so the sheet cannot drift.
use super::*;
use theme::Btn;

/// Sheet content: (section, [(action, keys)]). Keys use `+` between keycaps and ` / `
/// between alternatives.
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
            ("Frame", "F"),
        ],
    ),
    (
        "Create",
        &[
            ("New note", "N"),
            ("New sketch", "S"),
            ("Paste", "Ctrl+V"),
            ("Edit shape label", "Enter"),
            ("Frame selection", "Ctrl+Alt+F"),
        ],
    ),
    (
        "Edit",
        &[
            ("Undo", "Ctrl+Z"),
            ("Redo", "Ctrl+Y"),
            ("Duplicate", "Ctrl+D"),
            ("Lock, unlock", "Shift+L"),
            ("Select all", "Ctrl+A"),
            ("Delete", "Del"),
            ("Nudge", "icon:arrow-left+icon:arrow-right"),
            ("Bring to front / back", "] / ["),
            ("Cancel, deselect", "Esc"),
        ],
    ),
    (
        "View",
        &[
            ("Fit board", "Shift+1"),
            ("Zoom to selection", "Shift+2"),
            ("Grid snap", "Ctrl+'"),
            ("Find on canvas", "Ctrl+F"),
            ("Go to next frame", "Shift+F"),
            ("Interface scale", "Ctrl+= / Ctrl+-"),
        ],
    ),
    (
        "Folio",
        &[
            ("Command palette", "Ctrl+K"),
            ("In a terminal", "Ctrl+Shift+P"),
            ("Find a project", "Ctrl+P"),
            ("Rename project", "F2"),
            ("Library", "Ctrl+B"),
            ("Copy as image", "Ctrl+Shift+C"),
            ("Export selection", "Ctrl+Shift+E"),
            ("Settings", "Ctrl+,"),
            ("Shortcuts", "? / F1"),
        ],
    ),
    (
        "Arrange",
        &[
            ("Align left / right", "Alt+A / Alt+D"),
            ("Top / bottom", "Alt+W / Alt+S"),
            ("Distribute", "Alt+Shift+H"),
        ],
    ),
    ("Mouse", &[("Zoom", "Scroll"), ("Pan", "Space+Drag")]),
];
/// Sections shown in each of the three columns.
const COLUMNS: [&[usize]; 3] = [&[0, 1], &[2, 3], &[4, 5, 6]];
const HEAD: f32 = 28.;
const GAP: f32 = 12.;

/// Draws a key spec right-aligned at `right_center`: alternatives separated by a slash.
fn spec_keys(p: &Painter, right_center: Pos2, spec: &str, th: &theme::Theme) {
    let mut x = right_center.x;
    for (i, alt) in spec.split(" / ").collect::<Vec<_>>().into_iter().rev().enumerate() {
        if i > 0 {
            let r = label(p, pos2(x - 4., right_center.y), Align2::RIGHT_CENTER, "/", 12., th.faint, false);
            x = r.left() - 4.;
        }
        let r = keys(p, pos2(x, right_center.y), &split_keys(alt), th);
        x = r.left();
    }
}

impl App {
    pub(crate) fn help_ui(&mut self, ctx: &Context, r: Rect) {
        let open = self.ux.help && self.dialog.is_none();
        let th = t();
        let veil = motion::fade(ctx, Id::new("help-veil"), open, if open { 0.16 } else { 0.12 });
        if veil > 0. {
            ctx.layer_painter(LayerId::new(Order::Middle, Id::new("help-veil")))
                .rect_filled(r, 0, fade(th.veil, 0.85 * veil));
        }
        let col_w = ((r.width() - 48. - 56. - 48.) / 3.).min(232.);
        let rows_in = |c: &[usize]| c.iter().map(|&s| SHORTCUTS[s].1.len()).sum::<usize>() as f32;
        let heads_in = |c: &[usize]| c.len() as f32 * HEAD + GAP * c.len().saturating_sub(1) as f32;
        // Rows shrink a little on short windows so the whole sheet stays on screen.
        let fixed = 92. + 26.;
        let row = COLUMNS
            .iter()
            .map(|c| (r.height() - 24. - fixed - heads_in(c)) / rows_in(c).max(1.))
            .fold(30., f32::min)
            .clamp(22., 30.);
        let body = COLUMNS.iter().map(|c| heads_in(c) + rows_in(c) * row).fold(0., f32::max);
        let w = col_w * 3. + 48. + 56.;
        let h = fixed + body;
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
                    let any = label(
                        &p,
                        pos2(k2.right() + 6., sub.center().y),
                        Align2::LEFT_CENTER,
                        "anytime. Every command is also in",
                        13.,
                        th.muted,
                        false,
                    );
                    keys(&p, pos2(any.right() + 6. + keys_width(ctx, &["Ctrl", "K"]), sub.center().y), &["Ctrl", "K"], &th);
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
                        let mut y = rect.top() + 98.;
                        for (n, &s) in sections.iter().enumerate() {
                            if n > 0 {
                                y += GAP;
                            }
                            let (name, rows) = SHORTCUTS[s];
                            label(&p, pos2(x, y + 8.), Align2::LEFT_CENTER, &name.to_uppercase(), 11., th.muted, true);
                            y += HEAD;
                            for (what, k) in rows.iter() {
                                let cy = y + row / 2. - 2.;
                                let room = col_w - keys_width(ctx, &split_keys(k)) - 12.;
                                let shown = chrome::fit_text(ctx, what, 13.5, false, room.max(40.));
                                text(&p, pos2(x, cy), &shown, 13.5, th.ink, false);
                                spec_keys(&p, pos2(x + col_w, cy), k, &th);
                                y += row;
                            }
                        }
                        if c > 0 {
                            let lx = x - 12.;
                            p.line_segment(
                                [pos2(lx, rect.top() + 98.), pos2(lx, rect.bottom() - 22.)],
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
    use crate::tools::*;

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

    fn press(key: Key, modifiers: Modifiers) -> Vec<Event> {
        // Press and release, so the next case does not see a held key as a repeat.
        [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).to_vec()
    }
    /// Parses one key alternative of the sheet ("Ctrl+Shift+P", "Shift+1", "F2", "?").
    fn chord(spec: &str) -> Vec<Event> {
        if spec == "?" {
            return vec![Event::Text("?".into())];
        }
        let mut m = Modifiers::NONE;
        let mut key = None;
        for part in split_keys(spec) {
            match part {
                "Ctrl" => {
                    m.ctrl = true;
                    m.command = true;
                }
                "Shift" => m.shift = true,
                "Alt" => m.alt = true,
                "Del" => key = Some(Key::Delete),
                "Esc" => key = Some(Key::Escape),
                "'" => key = Some(Key::Quote),
                "," => key = Some(Key::Comma),
                "=" => key = Some(Key::Equals),
                "-" => key = Some(Key::Minus),
                "[" => key = Some(Key::OpenBracket),
                "]" => key = Some(Key::CloseBracket),
                k => key = Some(Key::from_name(k).unwrap_or_else(|| panic!("unknown key {k}"))),
            }
        }
        press(key.expect("a key"), m)
    }

    /// Presses every keyboard shortcut on the sheet in a real frame and checks its effect.
    #[test]
    fn every_listed_shortcut_works() {
        let ctx = Context::default();
        let r = rr(0., 0., 1220., 770.);
        let fresh = || {
            let mut a = crate::test_app(&ctx);
            a.data.library.hidden = true;
            crate::test_frame(&ctx, &mut a, r, vec![]);
            a
        };
        let run = |a: &mut App, ev: Vec<Event>| {
            crate::test_frame(&ctx, a, r, ev);
            crate::test_frame(&ctx, a, r, vec![]);
        };
        let notes = |a: &App| a.data.items.iter().filter(|o| o.kind == NOTE).count();
        let mut checked = 0;
        for (section, rows) in SHORTCUTS {
            for (what, spec) in rows.iter() {
                if *section == "Mouse" || spec.starts_with("icon:") {
                    continue; // Pointer gestures and nudge (arrows) are covered by board tests.
                }
                for alt in spec.split(" / ") {
                    let mut a = fresh();
                    let ok = match (*what, alt) {
                        ("Select", k) | ("Hand", k) | ("Pen", k) | ("Eraser", k) | ("Link", k) | ("Rectangle", k)
                        | ("Ellipse", k) | ("Arrow", k) | ("Text", k) | ("Frame", k) => {
                            a.tool = if k == "V" { PEN } else { SELECT };
                            run(&mut a, chord(k));
                            let want = match k {
                                "V" => SELECT,
                                "H" => HAND,
                                "P" => PEN,
                                "E" => ERASER,
                                "L" => LINK,
                                "R" => T_RECT,
                                "O" => T_ELLIPSE,
                                "A" => T_ARROW,
                                "F" => T_FRAME,
                                _ => T_TEXT,
                            };
                            a.tool == want
                        }
                        ("New note", k) => {
                            let n = notes(&a);
                            run(&mut a, chord(k));
                            notes(&a) == n + 1
                        }
                        ("New sketch", k) => {
                            let n = a.data.items.iter().filter(|o| o.kind == SKETCH).count();
                            run(&mut a, chord(k));
                            a.data.items.iter().filter(|o| o.kind == SKETCH).count() == n + 1
                        }
                        ("Paste", _) => {
                            // Ctrl+V arrives from the OS as a Paste event: text becomes a label.
                            let n = a.data.items.len();
                            run(&mut a, vec![Event::Paste("A pasted line".into())]);
                            a.data.items.len() == n + 1
                        }
                        ("Edit shape label", k) => {
                            run(&mut a, chord("R"));
                            let mut shape = Item::new(900, crate::model::RECT, 0., 0., String::new());
                            shape.w = 120.;
                            shape.h = 80.;
                            a.data.items.push(shape);
                            a.ed.selected = vec![900];
                            a.tool = SELECT;
                            run(&mut a, chord(k));
                            a.ed.editing == Some(900)
                        }
                        // A new note takes text focus, so undo and redo use a deletion instead.
                        ("Align left / right", k) | ("Top / bottom", k) | ("Distribute", k) => {
                            // Three rectangles on a diagonal: every align or distribute key moves one.
                            for (i, (x, y)) in [(0., 0.), (260., 140.), (700., 420.)].into_iter().enumerate() {
                                let mut o = Item::new(960 + i as u64, crate::model::RECT, x, y, String::new());
                                o.w = 120.;
                                o.h = 80.;
                                a.data.items.push(o);
                            }
                            a.ed.selected = vec![960, 961, 962];
                            a.tool = SELECT;
                            let before: Vec<Pos2> = (960..963).map(|id| a.find(id).rect().min).collect();
                            run(&mut a, chord(k));
                            (960..963).map(|id| a.find(id).rect().min).collect::<Vec<_>>() != before
                        }
                        ("Frame selection", k) => {
                            let id = a.data.items.iter().find(|o| o.kind == NOTE).map(|o| o.id).unwrap();
                            a.ed.selected = vec![id];
                            run(&mut a, chord(k));
                            let note = a.find(id).rect();
                            a.data.items.iter().any(|o| o.kind == crate::model::FRAME && o.rect().contains_rect(note.expand(40.)))
                                && a.ed.selected.len() == 1
                        }
                        ("Find on canvas", k) => {
                            run(&mut a, chord(k));
                            a.ed.find.open && ctx.memory(|m| m.has_focus(Id::new("find-field")))
                        }
                        ("Go to next frame", k) => {
                            let mut f = Item::new(950, crate::model::FRAME, 900., 600., String::new());
                            f.label = "Later".into();
                            a.data.items.push(f);
                            a.ed.goal = None;
                            run(&mut a, chord(k));
                            a.ed.selected == vec![950] && (a.ed.goal.is_some() || a.ed.glide.is_some())
                        }
                        ("Undo", k) => {
                            let n = notes(&a);
                            a.ed.selected = vec![a.data.items.iter().find(|o| o.kind == NOTE).unwrap().id];
                            run(&mut a, chord("Del"));
                            run(&mut a, chord(k));
                            notes(&a) == n
                        }
                        ("Redo", k) => {
                            let n = notes(&a);
                            a.ed.selected = vec![a.data.items.iter().find(|o| o.kind == NOTE).unwrap().id];
                            run(&mut a, chord("Del"));
                            run(&mut a, chord("Ctrl+Z"));
                            run(&mut a, chord(k));
                            notes(&a) == n - 1
                        }
                        ("Duplicate", k) => {
                            let id = a.data.items.iter().find(|o| o.kind == NOTE).map(|o| o.id).unwrap();
                            a.ed.selected = vec![id];
                            let n = notes(&a);
                            run(&mut a, chord(k));
                            notes(&a) == n + 1
                        }
                        ("Lock, unlock", k) => {
                            let id = a.data.items.iter().find(|o| o.kind == NOTE).map(|o| o.id).unwrap();
                            a.ed.selected = vec![id];
                            run(&mut a, chord(k));
                            let locked = a.data.items.iter().any(|o| o.id == id && o.locked);
                            run(&mut a, chord(k));
                            locked && a.data.items.iter().any(|o| o.id == id && !o.locked)
                        }
                        ("Select all", k) => {
                            run(&mut a, chord(k));
                            !a.data.items.is_empty() && a.ed.selected.len() == a.data.items.len()
                        }
                        ("Delete", k) => {
                            let id = a.data.items.iter().find(|o| o.kind == NOTE).map(|o| o.id).unwrap();
                            a.ed.selected = vec![id];
                            run(&mut a, chord(k));
                            !a.data.items.iter().any(|o| o.id == id)
                        }
                        ("Bring to front / back", k) => {
                            let first = a.data.items.iter().find(|o| o.kind >= SKETCH).map(|o| o.id).unwrap();
                            let last = a.data.items.iter().rev().find(|o| o.kind >= SKETCH).map(|o| o.id).unwrap();
                            let pick = if k == "]" { first } else { last };
                            a.ed.selected = vec![pick];
                            run(&mut a, chord(k));
                            let pos = a.data.items.iter().position(|o| o.id == pick).unwrap();
                            if k == "]" { pos == a.data.items.len() - 1 } else { pos == 0 }
                        }
                        ("Cancel, deselect", k) => {
                            let id = a.data.items[0].id;
                            a.ed.selected = vec![id];
                            run(&mut a, chord(k));
                            a.ed.selected.is_empty()
                        }
                        ("Fit board", k) | ("Zoom to selection", k) => {
                            a.zoom_to(1.9);
                            a.pan += vec2(900., -700.);
                            a.ed.goal = None;
                            if *what == "Zoom to selection" {
                                a.ed.selected = vec![a.data.items[0].id];
                            }
                            run(&mut a, chord(k));
                            a.ed.goal.is_some() || (a.z - 1.9).abs() > 0.01
                        }
                        ("Grid snap", k) => {
                            let before = a.ed.grid;
                            run(&mut a, chord(k));
                            a.ed.grid != before
                        }
                        ("Interface scale", k) => {
                            run(&mut a, chord(k));
                            let want = if k == "Ctrl+=" { 1.1 } else { 0.9 };
                            (a.ux.prefs.scale - want).abs() < 0.001
                        }
                        ("Command palette", k) | ("In a terminal", k) => {
                            run(&mut a, chord(k));
                            a.ux.palette.open
                        }
                        ("Find a project", k) => {
                            a.data.library.hidden = false;
                            run(&mut a, vec![]);
                            run(&mut a, chord(k));
                            ctx.memory(|m| m.has_focus(Id::new("library-search")))
                        }
                        ("Rename project", k) => {
                            a.data.library.hidden = false;
                            run(&mut a, vec![]);
                            run(&mut a, chord(k));
                            a.lib.renaming()
                        }
                        ("Library", k) => {
                            let before = a.data.library.hidden;
                            run(&mut a, chord(k));
                            a.data.library.hidden != before
                        }
                        ("Settings", k) => {
                            run(&mut a, chord(k));
                            a.ux.settings
                        }
                        // Tests write to a scratch clipboard and save folder (export.rs).
                        ("Copy as image", k) => {
                            crate::clipboard::take_test_copy();
                            run(&mut a, chord(k));
                            crate::clipboard::take_test_copy().is_some()
                        }
                        ("Export selection", k) => {
                            a.ed.selected = vec![a.data.items.iter().find(|o| o.kind == NOTE).unwrap().id];
                            let file = crate::export::test_saves().join(crate::export::selection_file(&a.data.library.project));
                            let _ = fs::remove_file(&file);
                            run(&mut a, chord(k));
                            file.exists()
                        }
                        ("Shortcuts", k) => {
                            run(&mut a, chord(k));
                            a.ux.help
                        }
                        other => panic!("no check for {other:?}: add one when adding a row"),
                    };
                    assert!(ok, "{what} ({alt}) did not work");
                    checked += 1;
                    // Leave text focus and overlays behind for the next case.
                    ctx.memory_mut(|m| m.stop_text_input());
                }
            }
        }
        assert!(checked >= 30, "only {checked} shortcuts checked");
    }
}
