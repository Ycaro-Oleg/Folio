use super::*;
pub(crate) fn sketch(p: &Painter, item: &Item, r: Rect, z: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    for line in &item.lines {
        if let Some(pt) = line.first() {
            p.circle_filled(r.min + Vec2::from(*pt) * z, 1.15 * z, INK);
        }
        p.add(Shape::line(
            line.iter().map(|a| r.min + Vec2::from(*a) * z).collect(),
            (2.25 * z, INK),
        ));
    }
}
pub(crate) fn connect(p: &Painter, a: Rect, b: Rect) {
    let delta = b.center() - a.center();
    let horizontal = delta.x.abs() > delta.y.abs();
    let u = if horizontal {
        vec2(delta.x.signum(), 0.)
    } else {
        vec2(0., delta.y.signum())
    };
    let s = a.center() + u * a.size() * 0.5;
    let e = b.center() - u * b.size() * 0.5;
    let d = u * (e.distance(s) * 0.42);
    p.add(Shape::line(
        (0..=40)
            .map(|i| {
                let t = i as f32 / 40.;
                s + (e - s) * t * t * (3. - 2. * t) + d * 3. * t * (1. - t) * (1. - 2. * t)
            })
            .collect(),
        (2., GREEN),
    ));
    p.circle_filled(s, 4., GREEN);
    for n in [-1., 1.] {
        p.line_segment([e, e - u * 10. + u.rot90() * n * 6.], (2., GREEN));
    }
}
impl App {
    pub(crate) fn save_board(&mut self) {
        if !self.dirty || !self.shot.is_empty() {
            return;
        }
        let tmp = self.path.with_extension("tmp");
        match fs::write(&tmp, serde_json::to_vec(&self.data).unwrap())
            .and_then(|_| fs::rename(tmp, &self.path))
        {
            Ok(()) => self.dirty = false,
            Err(e) => self.notice = format!("Save failed: {e}"),
        }
    }
    pub(crate) fn find(&self, id: u64) -> &Item {
        self.data.items.iter().find(|v| v.id == id).unwrap()
    }
    pub(crate) fn reset(&mut self) {
        self.source = None;
        self.focus = None;
        self.notice.clear();
        self.tool = 0;
    }
    pub(crate) fn add(&mut self, k: usize, ctx: &Context) -> Result<(), String> {
        let id = self.data.next;
        let mut item = Item::new(id, k, 0., 0., self.data.folder.clone());
        if k < SKETCH {
            let startup = if self.dialog == Some(Dialog::Add) {
                item.folder = self.setup.path()?;
                item.label = self.setup.label.trim().chars().take(40).collect();
                item.tint = self.setup.tint;
                item.font = self.setup.font;
                item.monitor = self.setup.monitor;
                if k == 3 {
                    self.setup.shell.as_str()
                } else {
                    ""
                }
            } else {
                ""
            };
            let mut term = Terminal::open(k, Path::new(&item.folder), ctx.clone(), false, startup)?;
            if let Some(b) = term.bridge.as_mut() {
                b.enabled = self.dialog == Some(Dialog::Add) && self.setup.canvas;
            }
            self.terms.insert(id, term);
        }
        self.reset();
        self.data.next += 1;
        item.x = self
            .data
            .items
            .iter()
            .map(|v| v.x + v.w + 55.)
            .reduce(f32::max)
            .unwrap_or(-item.w / 2.);
        item.y = -item.h / 2.;
        if k < SKETCH {
            self.focus = Some(id);
            if let Some(sheet) = self.data.items.iter().rev().find(|v| v.kind == SKETCH) {
                item.x = sheet.x + sheet.w + 72.;
                for o in &mut self.data.items {
                    if o.x >= item.x - 40. {
                        if o.kind == NOTE {
                            o.x = item.x - 308.;
                            o.y = 210.;
                        } else {
                            o.y += item.h + 45.;
                        }
                    }
                }
            }
        }
        self.data.items.push(item);
        self.fit(ctx.screen_rect());
        self.dirty = true;
        self.dialog = None;
        if k == SKETCH {
            self.tool = 1
        }
        Ok(())
    }
    pub(crate) fn fit(&mut self, r: Rect) {
        let r = self.viewport(r);
        let mut b = Rect::NOTHING;
        for i in &self.data.items {
            b = b.union(rr(i.x, i.y, i.w, i.h));
        }
        if b.is_positive() {
            self.z = ((r.width() - 90.) / b.width())
                .min((r.height() - 175.) / b.height())
                .clamp(0.28, 1.1);
            self.pan = -b.center().to_vec2() * self.z;
        } else {
            self.pan = Vec2::ZERO;
            self.z = 1.;
        }
    }
    pub(crate) fn board(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let p = ui.painter().clone();
        let view = self.viewport(r);
        let center = view.center() - vec2(0., 14.);
        let work = rr(view.left(), 58., view.width(), r.height() - 58.);
        let bg = ui.interact(work, Id::new("paper"), Sense::click_and_drag());
        let pointer = ctx.pointer_hover_pos().unwrap_or_default();
        let dock = self.dock_rect(r);
        let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
        let old_origin = center + self.pan;
        let hit = self
            .data
            .items
            .iter()
            .rev()
            .find(|o| {
                Rect::from_min_size(
                    old_origin + vec2(o.x, o.y) * self.z,
                    vec2(o.w, o.h) * self.z,
                )
                .contains(pointer)
            })
            .map(|o| o.id);
        let inside = hit.is_some_and(|id| self.terms.contains_key(&id));
        if self.dialog.is_none()
            && work.contains(pointer)
            && (!inside || ctx.input(|i| i.modifiers.ctrl))
        {
            let z =
                (self.z * (scroll * 0.002).exp() * ctx.input(|i| i.zoom_delta())).clamp(0.28, 2.0);
            self.pan += (pointer - old_origin) * (1. - z / self.z);
            self.z = z;
        }
        if bg.dragged() {
            self.pan += bg.drag_delta()
        }
        if bg.clicked() {
            self.focus = None;
            self.source = None;
        }
        let origin = center + self.pan;
        let z = self.z;
        p.image(
            self.texture.id(),
            r,
            Rect::from_min_size(Pos2::ZERO, r.size() / 384.),
            Color32::WHITE,
        );
        let gap = 23. * z.max(0.65);
        for i in 0..=(r.width() / gap) as i32 {
            for j in 0..=(r.height() / gap) as i32 {
                p.circle_filled(
                    pos2(
                        origin.x.rem_euclid(gap) + i as f32 * gap,
                        origin.y.rem_euclid(gap) + j as f32 * gap,
                    ),
                    0.8,
                    Color32::from_black_alpha(39),
                );
            }
        }
        let rects: HashMap<_, _> = self
            .data
            .items
            .iter()
            .map(|o| {
                (
                    o.id,
                    Rect::from_min_size(origin + vec2(o.x, o.y) * z, vec2(o.w, o.h) * z),
                )
            })
            .collect();
        for &(a, b) in &self.data.links {
            connect(&p, rects[&a], rects[&b]);
        }
        if let Some(id) = self.source {
            p.line_segment([rects[&id].center(), pointer], (1.7, GREEN));
        }
        let mut link = None;
        let mut resume = None;
        let mut raise = None;
        let mut undo = None;

        let cp = p.with_clip_rect(work);
        for o in &mut self.data.items {
            let id = o.id;
            let area = rects[&id];
            if !work.intersects(area) {
                continue;
            }
            let head = Rect::from_min_size(area.min, vec2(area.width(), 38. * z));
            let body = Rect::from_min_max(head.left_bottom(), area.max);
            let term = o.kind < SKETCH;
            let note = o.kind == NOTE;
            let focus = self.focus == Some(id);
            let color = if note {
                Color32::from_rgb(255, 226, 139)
            } else {
                CARD
            };
            surface(
                &cp,
                area,
                (14. * z) as u8,
                color,
                if focus || self.source == Some(id) {
                    GREEN
                } else {
                    LINE
                },
            );
            if term {
                cp.rect_filled(
                    body.shrink(1.),
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 11,
                        se: 11,
                    },
                    terminal::DARK,
                );
            }
            let active = hit == Some(id) && !dock.contains(pointer) && work.contains(pointer);
            let top = ui
                .interact(
                    Rect::from_min_max(head.min, head.max - vec2(74. * z, 0.)),
                    Id::new(("drag", id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            if top.dragged() && self.tool != 2 {
                o.x += top.drag_delta().x / z;
                o.y += top.drag_delta().y / z;
                self.dirty = true;
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                raise = Some(id)
            }
            if top.clicked() && self.tool != 2 {
                self.focus = Some(id);
                raise = Some(id)
            }
            icon(
                &cp,
                head.left_center() + vec2(21. * z, 0.),
                if term {
                    "square-terminal"
                } else if o.kind == IMAGE {
                    "image"
                } else if note {
                    "sticky-note"
                } else {
                    "notebook-pen"
                },
                17. * z,
                INK,
            );
            text(
                &cp,
                head.left_center() + vec2(39. * z, 0.),
                &short(o.name(), 12),
                15. * z,
                INK,
                true,
            );
            if term {
                let live = self.terms.get(&id).is_some_and(|t| !t.ended);
                if live && self.tool != 2 {
                    if let Some(bridge) = self.terms.get_mut(&id).and_then(|t| t.bridge.as_mut()) {
                        let toggle = Rect::from_center_size(
                            head.right_center() - vec2(53. * z, 0.),
                            vec2(32. * z, 29. * z),
                        );
                        if btn(
                            ui,
                            toggle,
                            "panels-top-left",
                            "",
                            if bridge.enabled {
                                "Pause canvas access"
                            } else {
                                "Allow this agent to read and edit this board"
                            },
                            bridge.enabled,
                        ) {
                            bridge.enabled = !bridge.enabled;
                            self.notice = if bridge.enabled {
                                "Canvas access on · ask the agent to use Folio canvas"
                            } else {
                                "Canvas access paused"
                            }
                            .into();
                        }
                    }
                }
                let tint = workspace::TINT[o.tint.min(4)];
                cp.line_segment(
                    [
                        head.left_bottom() + vec2(4., -1.),
                        head.right_bottom() - vec2(4., 1.),
                    ],
                    (2., tint),
                );
                if live && o.monitor && self.terms[&id].active() {
                    cp.circle_filled(head.right_center() - vec2(79. * z, 0.), 4., tint);
                    ctx.request_repaint_after(std::time::Duration::from_millis(320));
                }
                let title = if live {
                    Path::new(&o.folder)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string()
                } else {
                    "Stopped".into()
                };
                text(
                    &cp,
                    head.left_center() + vec2(137. * z, 0.),
                    &short(
                        &format!(
                            "{}  /  {title}",
                            if workspace::split(&o.folder).is_some() {
                                "WSL"
                            } else {
                                "Local"
                            }
                        ),
                        ((o.w - 205.) / 7.) as usize,
                    ),
                    12. * z,
                    SOFT,
                    false,
                );
            }
            if o.kind == IMAGE {
                if let Some(img) = self.lib.images.get(&id) {
                    fit_image(&cp, img, body.shrink(5. * z))
                } else {
                    text(&cp, body.center(), "Unavailable", 12., SOFT, false);
                }
            }
            if o.kind == SKETCH {
                cp.line_segment([head.left_bottom(), head.right_bottom()], (1., LINE));
                sketch(&cp, o, body, z);
                if o.lines.is_empty() {
                    let at = body.center();
                    icon(&cp, at - vec2(0., 25. * z), "pencil", 22. * z, SOFT);
                    cp.text(
                        at + vec2(0., 10. * z),
                        Align2::CENTER_CENTER,
                        "Draw your prototype here",
                        FontId::proportional(15. * z),
                        SOFT,
                    );
                }
            }
            if self.tool == 2 {
                let choice = ui
                    .interact(area.intersect(work), Id::new(("link", id)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if choice.hovered() {
                    cp.rect_stroke(area, 12, (2., GREEN), StrokeKind::Inside);
                }
                if choice.clicked() {
                    link = Some(id)
                }
                if let Some(t) = self.terms.get_mut(&id) {
                    t.paint(&cp, body.shrink(10. * z), z, false, 0.)
                }
                if note {
                    let g = cp.layout(
                        o.body.clone(),
                        FontId::proportional(15. * z),
                        INK,
                        body.width() - 24. * z,
                    );
                    cp.galley(body.min + vec2(12., 12.) * z, g, INK);
                }
                continue;
            }
            if o.kind == IMAGE {
                if ui
                    .interact(body.intersect(work), Id::new(("photo", id)), Sense::click())
                    .clicked()
                {
                    self.focus = Some(id);
                    raise = Some(id);
                }
            } else if note {
                let edit = ui.put(
                    body.shrink(12. * z),
                    TextEdit::multiline(&mut o.body)
                        .font(FontId::proportional(15. * z))
                        .frame(false)
                        .text_color(INK)
                        .hint_text("Write a note…"),
                );
                if edit.changed() {
                    self.dirty = true;
                }
                if edit.has_focus() {
                    self.focus = None;
                }
            } else if term {
                let screen = body;
                let content = ui
                    .interact(
                        screen.intersect(work),
                        Id::new(("term", id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::Text);
                if content.clicked() {
                    self.focus = Some(id);
                    raise = Some(id);
                }
                if let Some(t) = self.terms.get_mut(&id) {
                    t.paint(
                        &cp,
                        screen.shrink(11. * z),
                        z * (1. + o.font.min(2) as f32 * 0.15),
                        focus,
                        if active && !ctx.input(|i| i.modifiers.ctrl) {
                            scroll
                        } else {
                            0.
                        },
                    );
                }
                if self.terms.get(&id).is_none_or(|t| t.ended) {
                    if btn(
                        ui,
                        Rect::from_center_size(body.center(), vec2(130., 36.)),
                        "play",
                        "Start session",
                        "New process",
                        true,
                    ) {
                        resume = Some(id)
                    }
                }
            } else {
                let draw = ui
                    .interact(
                        body.intersect(work),
                        Id::new(("draw", id)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::Crosshair);
                if draw.drag_started() || draw.clicked() {
                    self.focus = Some(id);
                    o.lines.push(vec![]);
                    self.dirty = true;
                    if let Some(pt) = ctx.input(|i| i.pointer.press_origin()) {
                        o.lines
                            .last_mut()
                            .unwrap()
                            .push(((body.clamp(pt) - body.min) / z).into());
                    }
                }
                if (draw.dragged() || draw.clicked() || draw.drag_stopped()) && !o.lines.is_empty()
                {
                    let pt = (body.clamp(pointer) - body.min) / z;
                    let line = o.lines.last_mut().unwrap();
                    if line
                        .last()
                        .is_none_or(|v| (Vec2::from(*v) - pt).length() > 0.6)
                    {
                        line.push(pt.into());
                    }
                    self.dirty = true;
                    ctx.request_repaint();
                }
                if btn(
                    ui,
                    rr(
                        head.right() - 66. * z,
                        head.top() + 4. * z,
                        28. * z,
                        29. * z,
                    ),
                    "undo-2",
                    "",
                    "Undo stroke",
                    false,
                ) {
                    undo = Some(id)
                }
            }
            if btn(
                ui,
                rr(
                    head.right() - 34. * z,
                    head.top() + 4. * z,
                    28. * z,
                    29. * z,
                ),
                "x",
                "",
                "Close",
                false,
            ) {
                self.notice.clear();
                self.dialog = Some(Dialog::Close(id));
            }
            let corner = Rect::from_min_size(area.max - vec2(25., 25.), vec2(25., 25.));
            icon(
                &cp,
                corner.center(),
                "move-diagonal-2",
                13.,
                if term { LINE } else { SOFT },
            );
            let resize = ui
                .interact(corner, Id::new(("resize", id)), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeNwSe);
            if resize.dragged() && !resize.drag_started() {
                let d = resize.drag_delta() / z;
                let (mut mw, mut mh): (f32, f32) = if term { (380., 204.) } else { (214., 150.) };
                for pt in o.lines.iter().flatten() {
                    mw = mw.max(pt[0] + 4.);
                    mh = mh.max(pt[1] + 42.);
                }
                o.w = (o.w + d.x).clamp(mw, 2400.);
                o.h = (o.h + d.y).clamp(mh, 1800.);
                self.dirty = true;
            }
        }
        if let Some(id) = raise {
            let i = self.data.items.iter().position(|t| t.id == id).unwrap();
            let v = self.data.items.remove(i);
            self.data.items.push(v);
        }
        if let Some(id) = undo {
            self.data
                .items
                .iter_mut()
                .find(|i| i.id == id)
                .unwrap()
                .lines
                .pop();
            self.dirty = true;
        }
        if let Some(id) = link {
            self.choose_link(id)
        }
        if let Some(id) = resume {
            let o = self.find(id);
            match Terminal::spawn(o.kind, Path::new(&o.folder), ctx.clone(), false) {
                Ok(t) => {
                    self.terms.insert(id, t);
                    self.focus = Some(id)
                }
                Err(e) => self.notice = e,
            }
        }
        self.chrome(ui, r, ctx);
    }
}
