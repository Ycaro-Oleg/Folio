use super::*;
impl App {
    /// The floating tool dock at the bottom of the board.
    pub(crate) fn dock_rect(&self, r: Rect) -> Rect {
        let view = self.viewport(r);
        Rect::from_center_size(pos2(view.center().x, r.bottom() - 53.), vec2(436., 56.))
    }
    /// Top bar, zoom control, tool dock, undo banner and notices, drawn over the board.
    pub(crate) fn chrome(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let p = ui.painter().clone();
        let view = self.viewport(r);
        let dock = self.dock_rect(r);
        let z = self.z;
        p.rect_filled(rr(0., 0., r.width(), 58.), 0, CARD);
        p.line_segment([pos2(0., 58.), pos2(r.width(), 58.)], (1., LINE));
        icon(&p, pos2(32., 29.), "layers", 22., GREEN);
        text(&p, pos2(53., 28.), "Folio", 22., INK, true);
        icon(&p, pos2(125., 30.), "chevron-right", 15., SOFT);
        text(
            &p,
            pos2(149., 30.),
            &short(&self.data.library.project, 15),
            15.,
            SOFT,
            false,
        );
        if btn(
            ui,
            rr(r.width() - 157., 11., 139., 36.),
            "plus",
            "New terminal",
            "Open agent picker",
            true,
        ) {
            self.open_setup(false);
        }
        let (env, location) = if let Some((d, path)) = workspace::split(&self.data.folder) {
            (format!("WSL · {d}"), path)
        } else {
            ("Windows".into(), self.data.folder.clone())
        };
        if btn(
            ui,
            rr(330., 11., (r.width() - 510.).min(300.), 36.),
            "folder-open",
            &short(
                &format!(
                    "{}  /  {}",
                    env,
                    location.rsplit(['/', char::from(92)]).next().unwrap_or("")
                ),
                30,
            ),
            &format!("Project folder: {location}"),
            false,
        ) {
            self.open_setup(true);
        }
        let zoom = rr(view.right() - 166., 74., 148., 38.);
        surface(&p, zoom, 18, CARD, LINE);
        if btn(
            ui,
            rr(zoom.left() + 3., 77., 32., 32.),
            "minus",
            "",
            "Zoom out",
            false,
        ) {
            self.z = (self.z / 1.12).max(0.28)
        }
        if btn(
            ui,
            rr(zoom.left() + 36., 77., 74., 32.),
            "",
            &format!("{}%", (z * 100.).round()),
            "Fit canvas",
            false,
        ) {
            self.fit(r)
        }
        if btn(
            ui,
            rr(zoom.right() - 35., 77., 32., 32.),
            "plus",
            "",
            "Zoom in",
            false,
        ) {
            self.z = (self.z * 1.12).min(2.)
        }
        surface(&p, dock, 28, CARD, LINE);
        for (idx, (ic, tip)) in [
            ("mouse-pointer-2", "Move by title bar"),
            ("pencil", "Draw on a sketch"),
            ("link-2", "Link two items · repeat to remove"),
            ("notebook-pen", "New sketch"),
            ("sticky-note", "New note"),
            ("image-plus", "Import screenshots"),
            ("expand", "Fit canvas"),
        ]
        .iter()
        .enumerate()
        {
            if btn(
                ui,
                rr(
                    dock.left() + 9. + 44. * idx as f32,
                    dock.top() + 8.,
                    40.,
                    40.,
                ),
                ic,
                "",
                tip,
                idx == self.tool,
            ) {
                self.reset();
                match idx {
                    0..=2 => {
                        self.tool = idx;
                        if idx == 2 {
                            self.notice = "Choose two items · repeat a pair to unlink".into()
                        }
                        if idx == 1 {
                            self.notice = "Draw inside a sketch sheet".into()
                        }
                    }
                    3 => {
                        let _ = self.add(SKETCH, ctx);
                    }
                    4 => {
                        let _ = self.add(NOTE, ctx);
                    }
                    5 => self.pick(ctx),
                    _ => self.fit(r),
                }
            }
        }
        if btn(
            ui,
            rr(dock.right() - 110., dock.top() + 8., 101., 40.),
            "square-terminal",
            "Agent",
            "New terminal",
            true,
        ) {
            self.reset();
            self.open_setup(false);
        }
        if self.history.is_some()
            && btn(
                ui,
                rr(view.left() + 14., 76., 161., 34.),
                "undo-2",
                "Undo agent edit",
                "Restore the previous canvas",
                true,
            )
        {
            if let Some((items, links)) = self.history.take() {
                self.data.items = items;
                self.data.links = links;
                self.load_images(ctx);
                self.dirty = true;
                self.reset();
            }
        }
        if !self.notice.is_empty() {
            let n = Rect::from_center_size(dock.center() - vec2(0., 53.), vec2(485., 32.));
            p.rect_filled(n, 14, CARD);
            p.text(
                n.center(),
                Align2::CENTER_CENTER,
                self.notice.chars().take(72).collect::<String>(),
                FontId::proportional(13.),
                INK,
            );
        }
    }
}
