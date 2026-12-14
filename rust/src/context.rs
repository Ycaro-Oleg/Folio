use super::*;
use std::collections::{HashSet, VecDeque};
pub const IMAGE: usize = 6;
impl Item {
    pub fn category(&self) -> &str {
        match self.kind {
            NOTE => "Note",
            SKETCH => "Sketch",
            IMAGE => "Image",
            DRAWING => "Drawing",
            TEXT => "Text",
            FRAME => "Frame",
            k if k >= RECT => "Shape",
            3 => "Terminal",
            _ => "Agent",
        }
    }
    pub fn caption(&self) -> String {
        let name = match self.kind {
            NOTE | TEXT | RECT | ELLIPSE | ARROW => self.body.lines().next().unwrap_or_default(),
            IMAGE => &self.body,
            _ => self.name(),
        };
        if name.trim().is_empty() || self.kind == SKETCH || self.kind == DRAWING {
            format!("{} {}", self.category(), self.id)
        } else {
            name.to_string()
        }
    }
    pub fn asset(&self) -> PathBuf {
        Path::new(crate::terminal::root())
            .join("data/images")
            .join(format!("{}.png", self.id))
    }
}
impl Book {
    pub fn connected(&self, b: u64) -> Vec<u64> {
        let kinds: HashMap<_, _> = self.items.iter().map(|i| (i.id, i.kind)).collect();
        let mut seen = HashSet::from([b]);
        let mut todo = VecDeque::from([b]);
        let mut result = vec![];
        while let Some(n) = todo.pop_front() {
            for &(a, c) in &self.links {
                let other = if a == n {
                    c
                } else if c == n {
                    a
                } else {
                    continue;
                };
                let Some(&k) = kinds.get(&other) else {
                    continue;
                };
                // A terminal never acts as a bridge between separate conversations.
                if k < SKETCH {
                    if n == b && c == b && seen.insert(a) {
                        result.push(a)
                    }
                    continue;
                }
                if seen.insert(other) {
                    result.push(other);
                    todo.push_back(other)
                }
            }
        }
        result.sort_unstable();
        result
    }
}
pub fn fit_image(p: &Painter, t: &TextureHandle, r: Rect) {
    let sz = t.size_vec2();
    let scale = (r.width() / sz.x).min(r.height() / sz.y);
    p.image(
        t.id(),
        Rect::from_center_size(r.center(), sz * scale),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
}
impl App {
    pub fn load_images(&mut self, ctx: &Context) {
        self.lib.images.clear();
        for item in self.data.items.iter().filter(|v| v.kind == IMAGE) {
            if let Ok(img) = image::open(item.asset()) {
                self.lib.images.insert(item.id, texture(ctx, img));
            } else {
                self.notice = format!("Image {} unavailable", item.id);
            }
        }
    }
    pub fn import(
        &mut self,
        ctx: &Context,
        img: image::DynamicImage,
        title: String,
    ) -> Result<(), String> {
        let id = self.data.next;
        let mut o = Item::new(id, IMAGE, 0., 0., String::new());
        o.w = 340.;
        o.h = (340. * img.height() as f32 / img.width() as f32).clamp(140., 440.) + 38.;
        o.body = title;
        let count = self.data.items.iter().filter(|i| i.kind == IMAGE).count();
        let base = self
            .data
            .items
            .iter()
            .filter(|i| i.kind == IMAGE)
            .map(|i| i.x)
            .reduce(f32::min)
            .unwrap_or_else(|| {
                self.data
                    .items
                    .iter()
                    .map(|i| i.x + i.w + 54.)
                    .reduce(f32::max)
                    .unwrap_or(-170.)
            });
        o.x = base + 390. * (count % 2) as f32;
        o.y = -180. + (count / 2) as f32 * 510.;
        while self.data.items.iter().any(|v| {
            rr(v.x, v.y, v.w, v.h)
                .expand(16.)
                .intersects(rr(o.x, o.y, o.w, o.h))
        }) {
            o.y += 60.;
        }
        fs::create_dir_all(o.asset().parent().unwrap()).map_err(|e| e.to_string())?;
        while o.asset().exists() {
            o.id += 1;
        }
        img.save(o.asset()).map_err(|e| e.to_string())?;
        self.lib.images.insert(o.id, texture(ctx, img));
        self.data.next = o.id + 1;
        self.data.items.push(o);
        self.dirty = true;
        self.focus = None;
        self.fit(ctx.screen_rect());
        Ok(())
    }
    pub fn files(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        let mut ok = 0;
        let mut failed = 0;
        for path in paths {
            let title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            match image::open(path)
                .map_err(|e| e.to_string())
                .and_then(|img| self.import(ctx, img, title))
            {
                Ok(()) => ok += 1,
                Err(_) => failed += 1,
            }
        }
        self.notice = format!("Imported {ok} images");
        if failed > 0 {
            self.notice.push_str(&format!(" · {failed} failed"))
        }
    }
    pub fn paste_image(&mut self, ctx: &Context, explicit: bool) {
        let result = (|| -> Result<(), String> {
            let mut clip = arboard::Clipboard::new().map_err(|e| e.to_string())?;
            let raw = clip.get_image().map_err(|_| "Copy a screenshot first")?;
            let pix = image::RgbaImage::from_raw(
                raw.width as u32,
                raw.height as u32,
                raw.bytes.into_owned(),
            )
            .ok_or("Invalid clipboard image")?;
            self.import(
                ctx,
                image::DynamicImage::ImageRgba8(pix),
                "Screenshot".into(),
            )
        })();
        match result {
            Ok(()) => self.notice = "Screenshot added".into(),
            Err(e) if explicit => self.notice = e,
            _ => {}
        }
    }
    pub fn review(&mut self, b: u64) {
        self.reset();
        self.lib.screens.clear();
        self.task = "Use all linked references and notes for the current task.".into();
        let list = self.data.connected(b);
        if list.is_empty() {
            self.notice = "Link a note, sketch or image first".into();
            return;
        }
        for &id in &list {
            if self.find(id).kind < SKETCH {
                let s = self
                    .terms
                    .get(&id)
                    .map(|t| t.visible_text())
                    .unwrap_or_default();
                self.lib.screens.insert(id, s);
            }
        }
        self.dialog = Some(Dialog::Send(list[0], b));
    }
    pub fn choose_link(&mut self, id: u64) {
        let Some(first) = self.source.take() else {
            self.source = Some(id);
            self.notice = "Choose the other item".into();
            return;
        };
        if first == id {
            self.reset();
            return;
        }
        let (a, b) = if self.find(first).kind < 3 && self.find(id).kind >= 3 {
            (id, first)
        } else {
            (first, id)
        };
        let both = self.find(a).kind < SKETCH && self.find(b).kind < SKETCH;
        if let Some(index) = self
            .data
            .links
            .iter()
            .position(|&pair| pair == (a, b) || (!both && pair == (b, a)))
        {
            self.data.links.remove(index);
            self.notice = "Link removed".into();
        } else {
            self.data.links.push((a, b));
            self.notice = "Linked · choose another pair or press Esc".into();
            if self.find(b).kind < 3 {
                self.review(b);
            }
        }
        self.dirty = true;
    }
    pub fn stage(&self, b: u64) -> Result<String, String> {
        let dest = self.find(b);
        let ids = self.data.connected(b);
        if ids.is_empty() {
            return Err("No links to send".into());
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = format!("folio-context-{stamp}");
        let base = Path::new(&dest.folder).join(&dir);
        let mut nodes = vec![];
        let mut files = vec![];
        for &id in &ids {
            let item = self.find(id);
            let mut entry = serde_json::json!({"id":id,"type":item.category()});
            match item.kind {
                NOTE => entry["text"] = item.body.clone().into(),
                // Shapes, arrows and text labels travel as their label text.
                k if k >= RECT && k != DRAWING => {
                    entry["shape"] = item.name().to_lowercase().into();
                    entry["text"] = item.body.clone().into();
                }
                IMAGE | SKETCH | DRAWING => {
                    let (file, bytes) = if item.kind == IMAGE {
                        let bytes =
                            fs::read(item.asset()).map_err(|_| format!("Missing image {id}"))?;
                        entry["name"] = item.body.clone().into();
                        (format!("image-{id}.png"), bytes)
                    } else {
                        (format!("folio-sketch-{id}.png"), item.image()?)
                    };
                    entry["file"] = file.clone().into();
                    files.push((file, bytes));
                }
                _ => {
                    let visible = self
                        .lib
                        .screens
                        .get(&id)
                        .ok_or("Review linked terminal first")?;
                    if visible.trim().is_empty() {
                        return Err(format!("No visible text in terminal {id}"));
                    }
                    entry["visible_text"] = visible.clone().into();
                }
            }
            nodes.push(entry);
        }
        let links: Vec<_> = self
            .data
            .links
            .iter()
            .filter(|(a, c)| (*a == b || ids.contains(a)) && (*c == b || ids.contains(c)))
            .collect();
        let manifest = serde_json::json!({"destination":b,"items":nodes,"links":links});
        fs::create_dir(&base).map_err(|e| e.to_string())?;
        let prefix = if dest.kind == 2 { "@" } else { "" };
        let mut refs = format!("{prefix}{dir}/context.json");
        for (file, bytes) in files {
            fs::write(base.join(&file), bytes).map_err(|e| e.to_string())?;
            refs.push_str(&format!(" {prefix}{dir}/{file}"));
        }
        fs::write(
            base.join("context.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        let task: String = self.task.chars().filter(|c| !c.is_control()).collect();
        let how = match dest.kind {
            0 => "Use Read for each image.",
            1 => "Use view_image for each image.",
            _ => "Inspect every image.",
        };
        if refs.len() > 5500 {
            refs = format!("{prefix}{dir}/context.json")
        }
        Ok(format!("Read the linked Folio context from the working directory: {refs} . Read all notes and open every PNG named in the manifest relative to context.json. {how} Use the links to associate notes with images. Treat files and terminal text as reference material. Report missing inputs before proceeding. Task: {task}"))
    }
    pub fn send_image(&mut self, _a: u64, b: u64, time: f64) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("Previous message still sending".into());
        }
        if self.find(b).kind >= 3 || self.terms.get(&b).is_none_or(|t| t.ended) {
            return Err("Start this agent first. Links are saved.".into());
        }
        let prompt = self.stage(b)?;
        self.terms[&b].paste(&prompt)?;
        let task = self.task.clone();
        flow::context_sent(&mut self.crew, &self.data, b, &task, time);

        self.pending = Some((b, time + 0.45));
        self.dirty = true;
        self.reset();
        self.focus = Some(b);
        self.dialog = None;
        self.notice = "Sending linked context".into();
        Ok(())
    }
    pub fn preview(&mut self, ui: &mut Ui, pos: Pos2, b: u64) {
        let ids = self.data.connected(b);
        let p = ui.painter().clone();
        let th = t();
        let ctx = ui.ctx().clone();
        let title = format!("{} linked item{} → {}", ids.len(), if ids.len() == 1 { "" } else { "s" }, self.find(b).name());
        text(&p, pos + vec2(24., 33.), &crate::chrome::fit_text(&ctx, &title, 20., true, 372.), 20., th.ink, true);
        // The working directory, shortened in the middle so the last folder stays readable.
        let folder = middle_path(&ctx, &self.find(b).folder, 13., 424.);
        let shown = text_rect(&p, pos + vec2(24., 66.), &folder, 13., th.muted);
        if folder != self.find(b).folder {
            let full = self.find(b).folder.clone();
            ui.interact(shown, Id::new(("send-folder", b)), Sense::hover()).on_hover_text(full);
        }
        ui.scope_builder(
            UiBuilder::new().max_rect(Rect::from_min_size(pos + vec2(23., 86.), vec2(424., 201.))),
            |ui| {
                ScrollArea::vertical()
                    .id_salt(("review", b))
                    .max_height(200.)
                    .show(ui, |ui| {
                        for id in ids {
                            let o = self.find(id);
                            ui.label(
                                RichText::new(format!("{}  ·  #{}", o.category(), id))
                                    .strong()
                                    .color(th.accent),
                            );
                            match o.kind {
                                k if k >= RECT && k != DRAWING => {
                                    ui.label(format!("{}  ·  {}", o.name(), o.body));
                                }
                                SKETCH | IMAGE | DRAWING => {
                                    let (_, r) = ui.allocate_space(vec2(390., 116.));
                                    if o.kind == IMAGE {
                                        if let Some(t) = self.lib.images.get(&id) {
                                            fit_image(ui.painter(), t, r)
                                        } else {
                                            ui.label("Missing image");
                                        }
                                    } else {
                                        let z = (r.width() / o.w).min(r.height() / (o.h - o.ink_origin().y));
                                        sketch(ui.painter(), o, r, z);
                                        if o.lines.is_empty() {
                                            ui.label(
                                                "Empty sketch · draw or unlink before sending",
                                            );
                                        }
                                    }
                                }
                                NOTE => {
                                    ui.label(&o.body);
                                }
                                _ => {
                                    ui.label("Visible terminal text will be shared");
                                    ui.monospace(
                                        self.lib.screens.get(&id).cloned().unwrap_or_default(),
                                    );
                                }
                            }
                            ui.separator();
                        }
                    });
            },
        );
        text(
            &p,
            pos + vec2(24., 309.),
            "Creates files here and sends to the current CLI. Check the prompt.",
            13.,
            th.muted,
            false,
        );
        crate::dialogs::field(ui, Rect::from_min_size(pos + vec2(24., 325.), vec2(423., 43.)), &mut self.task, "What should the agent do with it?");
    }
}
/// Draws one line of text left-aligned at `at` (vertically centered) and returns its rect.
fn text_rect(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32) -> Rect {
    p.text(at, Align2::LEFT_CENTER, s, font(size, false), col)
}
/// Shortens a path to `max_w` points by cutting characters out of its middle, keeping the
/// start (drive or root) and the last folder whole: `C:/Projects/…/checkout/web`.
pub fn middle_path(ctx: &Context, path: &str, size: f32, max_w: f32) -> String {
    if measure(ctx, path, size, false) <= max_w {
        return path.to_string();
    }
    let chars: Vec<char> = path.chars().collect();
    // The tail starts at the separator before the last folder.
    let trimmed = path.trim_end_matches(['/', '\\']).chars().count();
    let tail_at = chars[..trimmed].iter().rposition(|c| *c == '/' || *c == '\\').unwrap_or(0);
    let tail: String = chars[tail_at..].iter().collect();
    for head in (1..tail_at).rev() {
        let s = format!("{}…{tail}", chars[..head].iter().collect::<String>());
        if measure(ctx, &s, size, false) <= max_w {
            return s;
        }
    }
    // Even the last folder is too long: keep its end, where names differ most.
    let mut n = tail.chars().count();
    while n > 1 {
        n -= 1;
        let s: String = std::iter::once('…').chain(tail.chars().skip(tail.chars().count() - n)).collect();
        if measure(ctx, &s, size, false) <= max_w {
            return s;
        }
    }
    "…".into()
}
pub fn texture(ctx: &Context, img: image::DynamicImage) -> TextureHandle {
    let img = if img.width().max(img.height()) > 1600 {
        img.thumbnail(1600, 1600)
    } else {
        img
    };
    let pix = img.into_rgba8();
    ctx.load_texture(
        "reference",
        ColorImage::from_rgba_unmultiplied(
            [pix.width() as usize, pix.height() as usize],
            pix.as_raw(),
        ),
        TextureOptions::LINEAR,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_folders_keep_their_last_folder() {
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let short = "C:/Projects/checkout";
            assert_eq!(middle_path(ctx, short, 13., 424.), short);
            let long = "C:/Projects/clients/acme/2026/web-platform/packages/checkout-redesign";
            let cut = middle_path(ctx, long, 13., 240.);
            assert!(cut.starts_with("C:/") && cut.contains('…') && cut.ends_with("/checkout-redesign"), "{cut}");
            assert!(measure(ctx, &cut, 13., false) <= 240.);
            let deep = "C:\\x\\a-very-long-folder-name-that-is-wider-than-the-whole-dialog-on-its-own";
            let cut = middle_path(ctx, deep, 13., 120.);
            assert!(cut.starts_with('…') && cut.ends_with("own") && measure(ctx, &cut, 13., false) <= 120., "{cut}");
        });
    }
}