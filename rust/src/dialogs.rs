use super::*;
impl App {
    pub(crate) fn modal(&mut self, ctx: &Context, r: Rect, d: Dialog, time: f64) {
        if d == Dialog::Add {
            self.setup_modal(ctx, r);
            return;
        }
        if d == Dialog::Quit {
            // Lists live sessions and stops them gracefully (agents feature, crew.rs).
            self.quit_modal(ctx, r);
            return;
        }
        let size = vec2(
            472.,
            match d {
                Dialog::Add => 348.,
                Dialog::Send(..) => 472.,
                Dialog::Create(_) => 247.,
                _ => 197.,
            },
        );
        let boxr = Rect::from_center_size(r.center(), size);
        let veil = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("shade")));
        veil.rect_filled(r, 0, Color32::from_black_alpha(94));
        Area::new(Id::new("dialog"))
            .order(Order::Foreground)
            .fixed_pos(boxr.min)
            .movable(false)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let root = ui.min_rect().min;
                let pos = |x, y| root + vec2(x, y);
                let field = |x, y, w, h| Rect::from_min_size(pos(x, y), vec2(w, h));
                let p = ui.painter().clone();
                surface(&p, field(0., 0., size.x, size.y), 22, CARD, LINE);
                let cancel = btn(ui, field(413., 16., 36., 36.), "x", "", "Cancel", false)
                    || ctx.input(|i| i.key_pressed(Key::Escape));
                if cancel {
                    self.dialog = None;
                    self.reset();
                    return;
                }
                let bottom = size.y - 62.;
                let ok;
                match d {
                    Dialog::Add => unreachable!(),
                    Dialog::Send(_, b) => {
                        self.preview(ui, root, b);
                        ok = "Send context";
                    }
                    Dialog::Create(folder) => {
                        text(
                            &p,
                            pos(24., 34.),
                            if folder { "New folder" } else { "New project" },
                            21.,
                            INK,
                            true,
                        );
                        text(
                            &p,
                            pos(24., 82.),
                            if folder {
                                "Folder name"
                            } else {
                                "Project name"
                            },
                            14.,
                            SOFT,
                            false,
                        );
                        ui.put(
                            field(24., 101., 421., 39.),
                            TextEdit::singleline(&mut self.lib.edit).margin(9.),
                        );
                        if !folder {
                            text(
                                &p,
                                pos(24., 155.),
                                &format!("In {}", self.lib.group),
                                13.,
                                SOFT,
                                false,
                            );
                        }
                        ok = if folder {
                            "Create folder"
                        } else {
                            "Create project"
                        };
                    }
                    Dialog::Close(id) => {
                        text(
                            &p,
                            pos(24., 38.),
                            &format!("Remove {}?", self.find(id).name()),
                            21.,
                            INK,
                            true,
                        );
                        text(
                            &p,
                            pos(24., 85.),
                            if self.find(id).kind < 4 {
                                "This ends the live process and removes this terminal."
                            } else {
                                "This removes the sheet and its links from this board."
                            },
                            15.,
                            SOFT,
                            false,
                        );
                        ok = "Remove";
                    }
                    Dialog::Quit => {
                        text(&p, pos(24., 38.), "End live sessions?", 21., INK, true);
                        text(
                            &p,
                            pos(24., 85.),
                            "The layout is saved. Running processes will stop.",
                            15.,
                            SOFT,
                            false,
                        );
                        ok = "End sessions";
                    }
                }
                if !self.notice.is_empty() {
                    text(
                        &p,
                        pos(24., bottom - 14.),
                        &self.notice.chars().take(65).collect::<String>(),
                        12.,
                        Color32::DARK_RED,
                        false,
                    );
                }
                if btn(
                    ui,
                    field(181., bottom, 108., 38.),
                    "",
                    if matches!(d, Dialog::Send(..)) {
                        "Keep links"
                    } else {
                        "Cancel"
                    },
                    "",
                    false,
                ) {
                    self.dialog = None;
                    self.reset();
                }
                if btn(ui, field(295., bottom, 151., 38.), "", ok, "", true) {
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
