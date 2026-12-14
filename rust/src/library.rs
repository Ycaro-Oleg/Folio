use super::*;
#[derive(Serialize, Deserialize, Default)]
pub struct Library {
    pub right: bool,
    pub hidden: bool,
    pub group: String,
    pub project: String,
    pub others: Vec<Page>,
    pub folders: Vec<String>,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Page {
    pub group: String,
    pub project: String,
    items: Vec<Item>,
    links: Vec<(u64, u64)>,
    pub folder: String,
}
#[derive(Default)]
pub struct Browser {
    pub images: HashMap<u64, TextureHandle>,
    pub screens: HashMap<u64, String>,
    pub edit: String,
    pub group: String,
    pub folded: std::collections::HashSet<String>,
}
impl Book {
    pub fn init(&mut self) {
        if self.library.project.is_empty() {
            self.library.project = "Sketchbook".into();
            self.library.group = "Personal".into();
            self.library.folders.push("Personal".into());
        }
    }
    pub fn switch(&mut self, i: usize) {
        let other = &mut self.library.others[i];
        std::mem::swap(&mut self.items, &mut other.items);
        std::mem::swap(&mut self.links, &mut other.links);
        std::mem::swap(&mut self.folder, &mut other.folder);
        std::mem::swap(&mut self.library.group, &mut other.group);
        std::mem::swap(&mut self.library.project, &mut other.project);
    }
}
impl App {
    pub fn viewport(&self, r: Rect) -> Rect {
        if self.data.library.hidden {
            return r;
        }
        let mut out = r;
        let width = (r.width() * 0.255).clamp(222., 272.);
        if self.data.library.right {
            out.max.x -= width;
        } else {
            out.min.x += width;
        }
        out
    }
    fn open_project(&mut self, i: usize, ctx: &Context) {
        self.data.switch(i);
        self.reset();
        self.dialog = None;
        self.dirty = true;
        self.lib.folded.remove(&self.data.library.group);
        self.load_images(ctx);
        self.fit(ctx.screen_rect());
    }
    pub fn create(&mut self, folder: bool, ctx: &Context) -> Result<(), String> {
        let name = self.lib.edit.trim().to_string();
        if name.is_empty() || name.chars().count() > 36 {
            return Err("Enter a name of up to 36 characters".into());
        }
        let l = &mut self.data.library;
        if folder {
            if l.folders.contains(&name) {
                return Err("Folder already exists".into());
            }
            l.folders.push(name.clone());
            self.lib.group = name;
            self.lib.edit.clear();
            self.dirty = true;
            self.dialog = Some(Dialog::Create(false));
            self.notice.clear();
        } else {
            if (l.project == name && l.group == self.lib.group)
                || l.others
                    .iter()
                    .any(|o| o.group == self.lib.group && o.project == name)
            {
                return Err("Project already exists in this folder".into());
            }
            let path = format!("{}/data/Projects/board-{}", crate::terminal::root(), self.data.next);
            self.data.next += 1;
            fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            let i = l.others.len();
            l.others.push(Page {
                group: self.lib.group.clone(),
                project: name,
                folder: path,
                ..Default::default()
            });
            self.open_project(i, ctx);
        }
        Ok(())
    }
    fn new_project(&mut self, group: String, folder: bool) {
        self.lib.group = group;
        self.lib.edit.clear();
        self.reset();
        self.dialog = Some(Dialog::Create(folder));
    }
    pub fn jump(&mut self, id: u64, screen: Rect) {
        if self.tool == 2 {
            self.choose_link(id);
            return;
        }
        self.reset();
        self.focus = Some(id);
        let area = self.viewport(screen);
        let index = self.data.items.iter().position(|v| v.id == id).unwrap();
        let o = self.data.items.remove(index);
        self.z = ((area.width() - 80.) / o.w)
            .min((area.height() - 195.) / o.h)
            .clamp(0.28, 1.25);
        self.pan = -vec2(o.x + o.w / 2., o.y + o.h / 2.) * self.z;
        self.data.items.push(o);
    }
    pub fn sidebar(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let v = self.viewport(r);
        let right = self.data.library.right;
        let p = ui.painter().clone();
        if btn(
            ui,
            rr(278., 12., 34., 34.),
            if right { "panel-right" } else { "panel-left" },
            "",
            "Show or hide library",
            false,
        ) {
            self.data.library.hidden = !self.data.library.hidden;
            self.dirty = true;
            self.fit(r);
            return;
        }
        if self.data.library.hidden {
            return;
        }
        let w = r.width() - v.width();
        let x = if right { v.right() } else { 0. };
        let cut = if right { x } else { w };
        let side = rr(x, 58., w, r.height() - 58.);
        p.rect_filled(side, 0, CARD);
        p.line_segment([pos2(cut, 58.), pos2(cut, r.bottom())], (1., LINE));
        text(&p, pos2(x + 16., 86.), "Projects", 17., INK, true);
        if btn(
            ui,
            rr(x + w - 112., 69., 32., 32.),
            "folder-plus",
            "",
            "New folder",
            false,
        ) {
            self.new_project(String::new(), true)
        }
        if btn(
            ui,
            rr(x + w - 78., 69., 32., 32.),
            "plus",
            "",
            "New project",
            false,
        ) {
            self.new_project(self.data.library.group.clone(), false)
        }
        if btn(
            ui,
            rr(x + w - 44., 69., 32., 32.),
            if right { "panel-left" } else { "panel-right" },
            "",
            "Move sidebar to other side",
            false,
        ) {
            self.data.library.right = !right;
            self.dirty = true;
        }
        let mid = (r.height() * 0.34).clamp(222., 340.);
        let mut switch = None;
        ui.scope_builder(
            UiBuilder::new().max_rect(rr(x + 9., 112., w - 18., mid - 120.)),
            |ui| {
                ScrollArea::vertical()
                    .id_salt("projects")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for group in self.data.library.folders.clone() {
                            let (id, row) = ui.allocate_space(vec2(w - 26., 32.));
                            let closed = self.lib.folded.contains(&group);
                            let h = ui
                                .interact(row, id, Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand);
                            let p = ui.painter();
                            if h.hovered() {
                                p.rect_filled(row, 7, HOVER);
                            }
                            icon(
                                p,
                                row.left_center() + vec2(12., 0.),
                                if closed {
                                    "chevron-right"
                                } else {
                                    "chevron-down"
                                },
                                14.,
                                SOFT,
                            );
                            icon(
                                p,
                                row.left_center() + vec2(34., 0.),
                                if closed { "folder" } else { "folder-open" },
                                16.,
                                SOFT,
                            );
                            text(
                                p,
                                row.left_center() + vec2(51., 0.),
                                &short(&group, 17),
                                14.,
                                INK,
                                true,
                            );
                            if h.clicked() {
                                if closed {
                                    self.lib.folded.remove(&group);
                                } else {
                                    self.lib.folded.insert(group.clone());
                                }
                            }
                            if btn(
                                ui,
                                rr(row.right() - 28., row.top() + 2., 27., 27.),
                                "plus",
                                "",
                                "Add project in folder",
                                false,
                            ) {
                                self.new_project(group.clone(), false);
                            }
                            if closed {
                                continue;
                            }
                            let mut entries: Vec<_> = self
                                .data
                                .library
                                .others
                                .iter()
                                .enumerate()
                                .filter(|(_, b)| b.group == group)
                                .map(|(i, b)| (b.project.clone(), Some(i)))
                                .collect();
                            if self.data.library.group == group {
                                entries.push((self.data.library.project.clone(), None));
                            }
                            entries.sort();
                            for (name, idx) in entries {
                                let (id, row) = ui.allocate_space(vec2(w - 26., 34.));
                                let h = ui
                                    .interact(row, id, Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                let p = ui.painter();
                                if idx.is_none() || h.hovered() {
                                    p.rect_filled(
                                        row,
                                        9,
                                        if idx.is_none() {
                                            Color32::from_rgb(224, 233, 208)
                                        } else {
                                            HOVER
                                        },
                                    );
                                }
                                icon(
                                    p,
                                    row.left_center() + vec2(34., 0.),
                                    "panels-top-left",
                                    15.,
                                    GREEN,
                                );
                                text(
                                    p,
                                    row.left_center() + vec2(51., 0.),
                                    &short(&name, 21),
                                    14.,
                                    if idx.is_none() { GREEN } else { INK },
                                    idx.is_none(),
                                );
                                if h.clicked() {
                                    switch = idx;
                                }
                                h.on_hover_text(name);
                            }
                        }
                    });
            },
        );
        if let Some(i) = switch {
            self.open_project(i, ctx);
            return;
        }
        p.line_segment([pos2(x + 14., mid), pos2(x + w - 14., mid)], (1., LINE));
        text(
            &p,
            pos2(x + 15., mid + 25.),
            &format!("On canvas   {}", self.data.items.len()),
            16.,
            INK,
            true,
        );
        if btn(
            ui,
            rr(x + w - 82., mid + 9., 32., 32.),
            "image-plus",
            "",
            "Import images",
            false,
        ) {
            self.pick(ctx)
        }
        if btn(
            ui,
            rr(x + w - 46., mid + 9., 32., 32.),
            "clipboard",
            "",
            "Paste screenshot",
            false,
        ) {
            self.paste_image(ctx, true)
        }
        let mut jump = None;
        let mut send = None;
        ui.scope_builder(
            UiBuilder::new().max_rect(rr(x + 8., mid + 51., w - 16., r.height() - mid - 104.)),
            |ui| {
                ScrollArea::vertical()
                    .id_salt((
                        "items",
                        &self.data.library.group,
                        &self.data.library.project,
                    ))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut order: Vec<_> = self.data.items.iter().collect();
                        order.sort_by_key(|i| i.id);
                        for o in order {
                            let (id, row) = ui.allocate_space(vec2(w - 25., 54.));
                            let h = ui
                                .interact(row, id, Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand);
                            let p = ui.painter();
                            let selected = self.focus == Some(o.id) || self.source == Some(o.id);
                            if selected || h.hovered() {
                                p.rect_filled(
                                    row,
                                    10,
                                    if selected {
                                        Color32::from_rgb(224, 233, 208)
                                    } else {
                                        HOVER
                                    },
                                );
                            }
                            let tile = Rect::from_center_size(
                                row.left_center() + vec2(22., 0.),
                                vec2(32., 32.),
                            );
                            let (glyph, bg) = match o.kind {
                                NOTE => ("sticky-note", Color32::from_rgb(252, 228, 150)),
                                SKETCH => ("notebook-pen", HOVER),
                                IMAGE => ("image", HOVER),
                                k if k >= RECT => (model::glyph(k), HOVER),
                                _ => ("square-terminal", Color32::from_rgb(214, 230, 213)),
                            };
                            p.rect_filled(tile, 8, bg);
                            if let Some(t) = self.lib.images.get(&o.id) {
                                fit_image(p, t, tile)
                            } else {
                                icon(p, tile.center(), glyph, 17., GREEN)
                            }
                            let clearance = if o.kind < 3 { 42. } else { 5. };
                            let p = p.with_clip_rect(p.clip_rect().intersect(Rect::from_min_max(
                                row.min,
                                row.max - vec2(clearance, 0.),
                            )));
                            text(
                                &p,
                                row.left_center() + vec2(48., -9.),
                                &short(&o.caption(), ((w - 80. - clearance) / 7.) as usize),
                                14.,
                                INK,
                                true,
                            );
                            let n = self
                                .data
                                .links
                                .iter()
                                .filter(|&&(a, b)| a == o.id || b == o.id)
                                .count();
                            let tag = if n > 0 {
                                format!(
                                    "{}  ·  {} link{}",
                                    o.category(),
                                    n,
                                    if n == 1 { "" } else { "s" }
                                )
                            } else {
                                o.category().into()
                            };
                            text(
                                &p,
                                row.left_center() + vec2(48., 10.),
                                &tag,
                                12.,
                                SOFT,
                                false,
                            );
                            if h.clicked() {
                                jump = Some(o.id)
                            }
                            h.on_hover_text(format!("{}  #{}", o.caption(), o.id));
                            if o.kind < 3
                                && btn(
                                    ui,
                                    rr(row.right() - 36., row.center().y - 16., 32., 32.),
                                    "send-horizontal",
                                    "",
                                    "Review linked context",
                                    false,
                                )
                            {
                                send = Some(o.id)
                            }
                        }
                    });
            },
        );
        if let Some(id) = jump {
            self.jump(id, r)
        }
        if let Some(id) = send {
            self.review(id)
        }
        if btn(
            ui,
            rr(x + 12., r.bottom() - 47., w - 24., 35.),
            "image-plus",
            "Import images",
            "Drop files or paste with Ctrl+V",
            false,
        ) {
            self.pick(ctx)
        }
    }
    pub fn pick(&mut self, ctx: &Context) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("Reference images", &["png", "jpg", "jpeg", "webp", "bmp"])
            .pick_files()
        {
            self.files(ctx, paths)
        }
    }
}
pub fn short(name: &str, n: usize) -> String {
    if name.chars().count() > n {
        format!(
            "{}…",
            name.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    } else {
        name.into()
    }
}
