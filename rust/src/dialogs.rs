//! Modal dialogs: create project or folder, remove an item, quit with live sessions, and the
//! review-before-send sheet (its body is drawn by context.rs `preview`).
//! Open and close motion (scale, fade, veil) is applied by `ux.rs` to the "dialog" layer.
use super::*;
use theme::{Btn, Tone};

/// Themed single-line text field with a focus ring. Returns the response of the editor.
pub(crate) fn field(ui: &mut Ui, r: Rect, value: &mut String, hint: &str) -> Response {
    let th = t();
    let p = ui.painter().clone();
    let hover_id = ui.id().with(("field-h", r.min.x as i32, r.min.y as i32));
    // The frame goes underneath the editor, which paints first.
    let frame = p.add(Shape::Noop);
    let res = ui.put(
        r.shrink2(vec2(12., 8.)),
        TextEdit::singleline(value)
            .frame(false)
            .margin(Margin::ZERO)
            .vertical_align(Align::Center)
            .font(font(14.5, false))
            .text_color(th.ink)
            .hint_text(RichText::new(hint).color(th.faint)),
    );
    ux::text_stop(ui, &res);
    let focus = res.has_focus();
    let hover = motion::fade(ui.ctx(), hover_id, res.hovered(), 0.1);
    let k = motion::fade(ui.ctx(), hover_id.with("f"), focus, 0.12);
    p.set(
        frame,
        epaint::RectShape::new(
            r,
            10,
            th.sunken,
            Stroke::new(1.0_f32, mix(mix(th.line_soft, th.line, hover), th.accent, k)),
            StrokeKind::Inside,
        ),
    );
    if k > 0. {
        p.rect_stroke(r.expand(2.), 12, Stroke::new(3.0_f32, fade(th.accent, 0.22 * k)), StrokeKind::Middle);
    }
    res
}

impl App {
    pub(crate) fn modal(&mut self, ctx: &Context, r: Rect, d: Dialog, time: f64) {
        // Tab stays inside the dialog (see ux.rs focus zones).
        ux::zone(ctx, ux::Zone::Dialog);
        if d == Dialog::Add {
            self.setup_modal(ctx, r);
            return;
        }
        if d == Dialog::Quit {
            // Lists live sessions and stops them gracefully (agents feature, crew.rs).
            self.quit_modal(ctx, r);
            return;
        }
        let th = t();
        let size = vec2(
            472.,
            match d {
                Dialog::Add => 348.,
                Dialog::Send(..) => 472.,
                Dialog::Create(_) => 276.,
                _ => 206.,
            },
        );
        let boxr = Rect::from_center_size(r.center(), size);
        let veil = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("shade")));
        veil.rect_filled(r, 0, th.veil);
        // Autofocus the first field when a dialog opens.
        let seen_id = Id::new("dialog-seen");
        let key = format!("{d:?}");
        let fresh = ctx.data(|m| m.get_temp::<String>(seen_id)) != Some(key.clone());
        if fresh {
            ctx.data_mut(|m| m.insert_temp(seen_id, key));
        }
        Area::new(Id::new("dialog"))
            .order(Order::Foreground)
            .fixed_pos(boxr.min)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let root = ui.min_rect().min;
                let pos = |x, y| root + vec2(x, y);
                let area = |x, y, w, h| Rect::from_min_size(pos(x, y), vec2(w, h));
                let p = ui.painter().clone();
                let frame = area(0., 0., size.x, size.y);
                // Reserve the frame below the content (the field paints its own border later).
                let bg = p.add(Shape::Noop);
                let cancel = Btn::icon("x")
                    .tip("Close")
                    .key("Esc")
                    .radius(10)
                    .sizes(16., 13.)
                    .show(ui, area(size.x - 52., 16., 36., 36.))
                    .clicked()
                    || ctx.input(|i| i.key_pressed(Key::Escape));
                if cancel {
                    self.dialog = None;
                    self.reset();
                    return;
                }
                let bottom = size.y - 62.;
                let (badge, tone_col, tone_soft) = match d {
                    Dialog::Create(true) => ("folder-plus", th.accent, th.accent_soft),
                    Dialog::Create(false) => ("panels-top-left", th.accent, th.accent_soft),
                    Dialog::Close(_) => ("trash-2", th.danger, th.danger_soft),
                    Dialog::Quit => ("power", th.warning, th.warning_soft),
                    _ => ("send-horizontal", th.accent, th.accent_soft),
                };
                let header = |title: &str| {
                    let b = area(24., 22., 40., 40.);
                    p.rect_filled(b, 12, tone_soft);
                    icon(&p, b.center(), badge, 19., tone_col);
                    let clip = p.with_clip_rect(area(76., 18., size.x - 140., 48.));
                    text(&clip, pos(76., 42.), title, 18., th.ink, true);
                };
                let mut submit = false;
                let ok;
                let destructive = matches!(d, Dialog::Close(_) | Dialog::Quit);
                match d {
                    Dialog::Add => unreachable!(),
                    Dialog::Send(_, b) => {
                        self.preview(ui, root, b);
                        ok = "Send context";
                    }
                    Dialog::Create(folder) => {
                        header(if folder { "New folder" } else { "New project" });
                        label(
                            &p,
                            pos(24., 92.),
                            Align2::LEFT_CENTER,
                            if folder { "Folder name" } else { "Project name" },
                            13.,
                            th.muted,
                            true,
                        );
                        let res = field(
                            ui,
                            area(24., 106., size.x - 48., 42.),
                            &mut self.lib.edit,
                            if folder { "Client work" } else { "Checkout redesign" },
                        );
                        if fresh {
                            res.request_focus();
                        }
                        submit = res.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let caption = if folder {
                            "Folders group projects in the library.".to_string()
                        } else {
                            format!("In {} · each project has its own board", self.lib.group)
                        };
                        icon(&p, pos(31., 166.), if folder { "info" } else { "folder" }, 13., th.faint);
                        text(&p, pos(44., 166.), &short(&caption, 58), 12.5, th.muted, false);
                        ok = if folder { "Create folder" } else { "Create project" };
                    }
                    Dialog::Close(id) => {
                        let item = self.find(id);
                        header(&format!("Remove {}?", short(item.name(), 26)));
                        let body = if item.kind < SKETCH {
                            "This ends the live process and removes the terminal from the board."
                        } else {
                            "This removes the item and its links from this board."
                        };
                        let g = ui.fonts(|f| f.layout(body.into(), font(14., false), th.muted, size.x - 100.));
                        p.galley(pos(76., 64.), g, th.muted);
                        ok = "Remove";
                    }
                    Dialog::Quit => {
                        header("End live sessions?");
                        let g = ui.fonts(|f| {
                            f.layout(
                                "The board layout is saved. Running terminals and agents will stop.".into(),
                                font(14., false),
                                th.muted,
                                size.x - 100.,
                            )
                        });
                        p.galley(pos(76., 64.), g, th.muted);
                        ok = "End sessions";
                    }
                }
                p.set(bg, elevate_shapes(frame, &th));
                if !matches!(d, Dialog::Send(..)) {
                    p.line_segment(
                        [pos(0., bottom - 18.), pos(size.x, bottom - 18.)],
                        (1., th.line_soft),
                    );
                }
                if !self.notice.is_empty() {
                    let y = if matches!(d, Dialog::Send(..)) { bottom - 14. } else { bottom + 19. };
                    let room = if matches!(d, Dialog::Send(..)) { size.x - 48. } else { 140. };
                    icon(&p, pos(31., y), "circle-alert", 14., th.danger);
                    let msg = chrome::fit_text(ctx, &self.notice, 12.5, false, room);
                    text(&p, pos(44., y), &msg, 12.5, th.danger, false);
                }
                let secondary = if matches!(d, Dialog::Send(..)) { "Keep links" } else { "Cancel" };
                if Btn::new("", secondary)
                    .tone(Tone::Soft)
                    .radius(11)
                    .show(ui, area(size.x - 24. - 151. - 8. - 108., bottom, 108., 38.))
                    .clicked()
                {
                    self.dialog = None;
                    self.reset();
                }
                let primary = Btn::new("", ok)
                    .tone(if destructive { Tone::Danger } else { Tone::Primary })
                    .radius(11)
                    .show(ui, area(size.x - 24. - 151., bottom, 151., 38.))
                    .clicked();
                if primary || submit {
                    let result = match d {
                        Dialog::Add => unreachable!(),
                        Dialog::Create(folder) => self.create(folder, ctx),
                        Dialog::Send(a, b) => self.send_image(a, b, time),
                        Dialog::Close(id) => {
                            self.terms.remove(&id);
                            self.history = None;
                            self.data.items.retain(|o| o.id != id);
                            self.data.links.retain(|&(a, b)| a != id && b != id);
                            self.reset();
                            self.dirty = true;
                            self.dialog = None;
                            Ok(())
                        }
                        Dialog::Quit => {
                            self.allow_exit = true;
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                            Ok(())
                        }
                    };
                    if let Err(e) = result {
                        self.notice = e;
                    }
                }
            });
    }
}

/// Dialog surface (shadow, fill, hairline) as one shape, to place under content painted earlier.
fn elevate_shapes(r: Rect, th: &theme::Theme) -> Shape {
    Shape::Vec(vec![
        Shape::Rect(shadow(3).as_shape(r, 20)),
        Shape::Rect(epaint::RectShape::new(
            r,
            20,
            th.raised,
            Stroke::new(1.0_f32, th.line_soft),
            StrokeKind::Inside,
        )),
    ])
}
