#![windows_subsystem = "windows"]
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
const BG: Color32 = Color32::from_rgb(21, 23, 28);
const PANEL: Color32 = Color32::from_rgb(31, 34, 41);
const EDGE: Color32 = Color32::from_rgb(57, 61, 72);
const WHITE: Color32 = Color32::from_rgb(242, 244, 248);
const SUB: Color32 = Color32::from_rgb(169, 176, 192);
const GREEN: Color32 = Color32::from_rgb(161, 234, 197);
const PURPLE: Color32 = Color32::from_rgb(184, 174, 255);
const GOLD: Color32 = Color32::from_rgb(255, 209, 141);
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
fn label(p: &Painter, c: Pos2, a: Align2, s: &str, size: f32, col: Color32, bold: bool) {
    let family = if bold {
        FontFamily::Name("bold".into())
    } else {
        FontFamily::Proportional
    };
    p.text(c, a, s, FontId::new(size, family), col);
}
fn boxy(p: &Painter, r: Rect, rad: u8, bg: Color32, line: Color32) {
    p.rect(r, rad, bg, Stroke::new(1_f32, line), StrokeKind::Inside);
}
fn button(ui: &mut Ui, r: Rect, s: &str, active: bool) -> bool {
    let res = ui
        .interact(
            r,
            ui.id().with((s, r.min.x as i32, r.min.y as i32)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let a = ui
        .ctx()
        .animate_bool_with_time(res.id.with("hover"), res.hovered(), 0.115);
    let d = ui.ctx().animate_bool_with_time(
        res.id.with("down"),
        res.is_pointer_button_down_on(),
        0.075,
    );
    let bg = if active { GREEN } else { PANEL };
    let r = r.shrink(d * 1.6);
    boxy(
        ui.painter(),
        r,
        10,
        bg,
        if res.has_focus() {
            PURPLE
        } else if active {
            GREEN
        } else {
            EDGE
        },
    );
    ui.painter()
        .rect_filled(r, 10, Color32::from_white_alpha((a * 24.) as u8));
    label(
        ui.painter(),
        r.center(),
        Align2::CENTER_CENTER,
        s,
        14.,
        if active { BG } else { WHITE },
        true,
    );
    res.clicked()
}
fn emblem(p: &Painter, c: Pos2, k: usize, z: f32) {
    let tint = [GOLD, GREEN, PURPLE][k % 3];
    for i in 0..(if k == 0 { 3 } else { 8 }) {
        let a = i as f32 * std::f32::consts::TAU / 8.;
        let v = Vec2::angled(a);
        if k == 0 {
            let q = c + vec2(0., (i as f32 - 1.) * 6. * z);
            p.line_segment(
                [q - vec2(9. * z, 0.), q + vec2((9. - 3. * i as f32) * z, 0.)],
                (3. * z, tint),
            );
        } else if k == 1 {
            p.line_segment([c + v * 4. * z, c + v * 12. * z], (3. * z, tint));
        } else {
            p.circle_filled(c + v * 8. * z, 3.8 * z, tint);
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
struct Node {
    title: String,
    body: String,
    kind: usize,
    x: f32,
    y: f32,
}
fn seed() -> Vec<Node> {
    [
        (
            "The brief",
            "Create a field guide to the night sky for first-time observers.",
            -380.,
            -105.,
        ),
        (
            "Researcher",
            "Find three constellations visible without a telescope.",
            -78.,
            -174.,
        ),
        (
            "Editor",
            "Turn the findings into a short guide for beginners.",
            123.,
            54.,
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(kind, (title, body, x, y))| Node {
        title: title.into(),
        body: body.into(),
        kind,
        x,
        y,
    })
    .collect()
}
#[derive(Serialize, Deserialize)]
struct Doc {
    nodes: Vec<Node>,
    links: Vec<(usize, usize)>,
    ink: Vec<Vec<[f32; 2]>>,
    quiet: bool,
}
impl Default for Doc {
    fn default() -> Self {
        Self {
            nodes: seed(),
            links: vec![(0, 1), (1, 2)],
            ink: vec![],
            quiet: false,
        }
    }
}
fn card(p: &Painter, n: &Node, r: Rect, z: f32, sel: bool, hover: bool) {
    let accent = [GOLD, GREEN, PURPLE][n.kind % 3];
    let f = |x, y| r.min + vec2(x, y) * z;
    for i in 1..=6 {
        p.rect_filled(
            r.translate(vec2(0., 4.)).expand(i as f32),
            18,
            Color32::from_black_alpha(7),
        );
    }
    boxy(
        p,
        r,
        (17. * z) as u8,
        if n.kind == 0 {
            Color32::from_rgb(51, 45, 37)
        } else {
            PANEL
        },
        if sel || hover { accent } else { EDGE },
    );
    let p = &p.with_clip_rect(p.clip_rect().intersect(r.shrink(4.)));
    emblem(p, f(28., 29.), n.kind, z);
    label(
        p,
        f(52., 29.),
        Align2::LEFT_CENTER,
        &n.title,
        17. * z,
        WHITE,
        true,
    );
    p.line_segment(
        [f(17., 54.), f(237., 54.)],
        (1., Color32::from_white_alpha(23)),
    );
    let galley = p.layout(
        n.body.clone(),
        FontId::proportional(15. * z),
        WHITE,
        213. * z,
    );
    p.with_clip_rect(
        p.clip_rect()
            .intersect(Rect::from_min_max(f(16., 62.), f(239., 133.))),
    )
    .galley(f(19., 66.), galley, WHITE);
    label(
        p,
        f(19., 149.),
        Align2::LEFT_CENTER,
        if n.kind == 0 {
            "NOTE"
        } else {
            "AGENT    /    OFFLINE"
        },
        11. * z,
        accent,
        true,
    );
}
fn wire(p: &Painter, a: Rect, b: Rect, progress: f32, active: bool) {
    let v = b.center() - a.center();
    let h = v.x.abs() > v.y.abs() * 1.42;
    let u = if h {
        vec2(v.x.signum(), 0.)
    } else {
        vec2(0., v.y.signum())
    };
    let w = if h { a.width() / 2. } else { a.height() / 2. };
    let s = a.center() + u * w;
    let e = b.center() - u * w;
    let d = u * (s.distance(e) * 0.47);
    let bez = |t: f32| {
        let k = 1. - t;
        s + (e - s) * (t * t * (3. - 2. * t)) + d * (3. * k * t * (k - t))
    };
    p.add(Shape::line(
        (0..=48).map(|i| bez(i as f32 / 48.)).collect(),
        Stroke::new(
            2_f32,
            if active {
                GREEN
            } else {
                Color32::from_rgb(123, 132, 156)
            },
        ),
    ));
    p.circle_filled(s, 4., GREEN);
    for sign in [-1., 1.] {
        p.line_segment([e, e - u * 9. + u.rot90() * 5. * sign], (2., GREEN));
    }
    if active {
        let q = bez(progress);
        p.circle_filled(q, 10., GREEN.gamma_multiply(0.2));
        p.circle_filled(q, 4., GREEN);
    }
}
struct Studio {
    doc: Doc,
    path: PathBuf,
    step: usize,
    started: f64,
    tool: usize,
    pan: Vec2,
    z: f32,
    selected: Option<usize>,
    from: Option<usize>,
    run: Option<f64>,
    shot: String,
    frames: u32,
    error: bool,
    dirty: bool,
}
impl Studio {
    fn save_doc(&mut self) {
        if !self.shot.is_empty() || !self.dirty {
            return;
        }
        let temp = self.path.with_extension("tmp");
        self.error = fs::write(&temp, serde_json::to_vec_pretty(&self.doc).unwrap())
            .and_then(|_| fs::rename(temp, &self.path))
            .is_err();
        self.dirty = self.error;
    }
    fn intro(&mut self, ui: &mut Ui, r: Rect, time: f64) {
        let center = r.center();
        let p = ui.painter().clone();
        let t = if self.doc.quiet || !self.shot.is_empty() {
            1.
        } else {
            ((time - self.started) / 0.62).clamp(0., 1.) as f32
        };
        let ease = 1. - (1. - t).powi(3);
        if t < 1. {
            ui.ctx().request_repaint();
        }
        let color = [PURPLE, GREEN, GOLD][self.step];
        let mut sky = Mesh::default();
        let origin = center - vec2(0., 155.);
        sky.colored_vertex(
            origin,
            match self.step {
                0 => Color32::from_rgb(62, 56, 100),
                1 => Color32::from_rgb(25, 69, 68),
                _ => Color32::from_rgb(80, 56, 48),
            },
        );
        for i in 0..=80u32 {
            let dir = Vec2::angled(i as f32 * std::f32::consts::TAU / 80.);
            sky.colored_vertex(origin + vec2(dir.x * 745., dir.y * 405.), BG);
            if i > 0 {
                sky.add_triangle(0, i, i + 1);
            }
        }
        p.add(Shape::mesh(sky));
        for i in 0..135 {
            let q = pos2(
                (i * 271 % 997) as f32 / 997. * r.width(),
                (i * i * 17 % 541) as f32 / 541. * center.y,
            );
            p.circle_filled(
                q,
                if i % 9 == 0 { 1.5 } else { 0.75 },
                Color32::from_white_alpha(65),
            );
        }
        label(
            &p,
            pos2(center.x, 50.),
            Align2::CENTER_CENTER,
            "F O L I O    /    S T U D I O",
            13.,
            color,
            true,
        );
        let at = center + vec2(0., -100. + (1. - ease) * 26.);
        let nodes = seed();
        let count = self.step + 1;
        let cards: Vec<_> = (0..count)
            .map(|i| {
                let x = i as f32 - (count as f32 - 1.) / 2.;
                Rect::from_center_size(
                    at + vec2(x * (236. + 42. * ease), x * x * 28. - 12.),
                    vec2(254., 170.) * 0.88,
                )
            })
            .collect();
        for i in 1..count {
            wire(&p, cards[i - 1], cards[i], t, true);
        }
        for i in 0..count {
            card(&p, &nodes[i], cards[i], 0.88, false, false);
        }
        let y = center.y + 50.;
        for i in 0..3 {
            p.rect_filled(
                rect(center.x - 32. + 23. * i as f32, y, 17., 4.),
                2,
                if self.step == i { color } else { EDGE },
            );
        }
        label(
            &p,
            pos2(center.x, y + 49.),
            Align2::CENTER_CENTER,
            [
                "Start with a thought.",
                "Give it a teammate.",
                "Trace the handoff.",
            ][self.step],
            32.,
            WHITE,
            true,
        );
        label(
            &p,
            pos2(center.x, y + 92.),
            Align2::CENTER_CENTER,
            [
                "Pin a note anywhere, or draw directly on the canvas.",
                "Select an agent to edit its role and instructions beside the board.",
                "Connect cards to plan a route. Preview shows the path offline.",
            ][self.step],
            16.,
            SUB,
            false,
        );
        let next = button(
            ui,
            rect(center.x - 91., y + 135., 182., 45.),
            if self.step == 2 {
                "Open workspace"
            } else {
                "Continue  →"
            },
            true,
        ) || ui.input(|i| i.key_pressed(Key::Enter));
        if next {
            self.step += 1;
            self.started = time;
        }
        if button(
            ui,
            rect(r.right() - 130., 24., 104., 34.),
            "Skip tour",
            false,
        ) {
            self.step = 3;
        }
        if button(
            ui,
            rect(24., 24., 154., 34.),
            if self.doc.quiet {
                "Motion reduced"
            } else {
                "Reduce motion"
            },
            false,
        ) {
            self.doc.quiet = !self.doc.quiet;
        }
        if self.step == 3 {
            self.dirty = true;
        }
    }
    fn board(&mut self, ui: &mut Ui, r: Rect, time: f64) {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.selected = None;
            self.from = None;
            self.tool = 0;
        }
        let amount = ctx.animate_bool_with_time(
            Id::new("inspector"),
            self.selected.is_some(),
            if self.doc.quiet { 0.001 } else { 0.23 },
        );
        let width = amount * 310.;
        let space = rect(0., 62., r.width() - width, r.height() - 62.);
        let center = space.center() - vec2(0., 26.);
        let response = ui.interact(space, Id::new("canvas"), Sense::click_and_drag());
        let pt = ui.input(|i| i.pointer.hover_pos()).unwrap_or_default();
        if space.contains(pt) && !ctx.wants_keyboard_input() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let z = (self.z * (scroll * 0.002).exp()).clamp(0.38, 1.8);
            self.pan += (pt - center - self.pan) * (1. - z / self.z);
            self.z = z;
        }
        let z = self.z * (space.width() / 850.).min(1.);
        let origin = center + self.pan;
        let cp = p.with_clip_rect(space);
        let spacing = 26. * z;
        for i in 0..=(space.width() / spacing) as usize {
            for j in 0..=(r.height() / spacing) as usize {
                cp.circle_filled(
                    pos2(
                        origin.x.rem_euclid(spacing) + i as f32 * spacing,
                        origin.y.rem_euclid(spacing) + j as f32 * spacing,
                    ),
                    1.,
                    Color32::from_gray(52),
                );
            }
        }
        if response.dragged() {
            if self.tool == 1 {
                if response.drag_started() || self.doc.ink.is_empty() {
                    self.doc.ink.push(vec![]);
                }
                self.doc
                    .ink
                    .last_mut()
                    .unwrap()
                    .push(((pt - origin) / z).into());
                self.dirty = true;
            } else {
                self.pan += response.drag_delta();
            }
        }
        if response.clicked() {
            self.selected = None;
            self.from = None;
        }
        for line in &self.doc.ink {
            cp.add(Shape::line(
                line.iter().map(|a| origin + Vec2::from(*a) * z).collect(),
                (2.5 * z, GOLD),
            ));
        }
        let rects: Vec<_> = self
            .doc
            .nodes
            .iter()
            .map(|n| Rect::from_min_size(origin + vec2(n.x, n.y) * z, vec2(254., 170.) * z))
            .collect();
        let phase = self.run.map(|t| ((time - t) / 0.88) as f32).unwrap_or(-1.);
        if phase >= self.doc.links.len() as f32 {
            self.run = None;
        }
        if self.run.is_some() {
            ctx.request_repaint();
        }
        for (i, &(a, b)) in self.doc.links.iter().enumerate() {
            wire(
                &cp,
                rects[a],
                rects[b],
                if self.doc.quiet { 0.5 } else { phase.fract() },
                phase.floor() == i as f32,
            );
        }
        if let Some(a) = self.from {
            cp.line_segment([rects[a].center(), pt], (1.5, GREEN));
        }
        for (i, n) in self.doc.nodes.iter_mut().enumerate() {
            let rr = rects[i];
            let h = ui
                .interact(
                    rr.intersect(space),
                    Id::new(("card", i)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(if self.tool == 2 {
                    CursorIcon::Crosshair
                } else {
                    CursorIcon::Grab
                });
            if h.dragged() {
                let d = h.drag_delta() / z;
                n.x += d.x;
                n.y += d.y;
                self.dirty = true;
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            }
            if h.clicked() {
                if self.tool == 2 {
                    if let Some(a) = self.from.take() {
                        if a != i {
                            let link = (a, i);
                            if self.doc.links.contains(&link) {
                                self.doc.links.retain(|q| *q != link);
                            } else {
                                self.doc.links.push(link);
                            }
                            self.dirty = true;
                        }
                    } else {
                        self.from = Some(i);
                    }
                } else {
                    self.selected = Some(i);
                }
            }
            let lift = if self.doc.quiet {
                0.
            } else {
                ctx.animate_bool_with_time(h.id.with(1), h.dragged(), 0.12) * 4.
            };
            card(
                &cp,
                n,
                rr.translate(vec2(0., -lift)),
                z,
                self.selected == Some(i) || self.from == Some(i),
                h.hovered(),
            );
        }
        p.rect_filled(rect(0., 0., r.width(), 62.), 0, PANEL);
        emblem(&p, pos2(33., 31.), 1, 1.);
        label(
            &p,
            pos2(56., 30.),
            Align2::LEFT_CENTER,
            "Folio",
            22.,
            WHITE,
            true,
        );
        label(
            &p,
            pos2(128., 31.),
            Align2::LEFT_CENTER,
            "/     Studio     /     Night sky",
            15.,
            SUB,
            false,
        );
        if button(ui, rect(r.width() - 267., 12., 86., 38.), "Tour", false) {
            self.step = 0;
            self.started = time;
            self.run = None;
        }
        if button(
            ui,
            rect(r.width() - 169., 12., 148., 38.),
            if self.run.is_some() {
                "Stop"
            } else {
                "Preview links"
            },
            true,
        ) {
            self.run = if self.run.is_some() { None } else { Some(time) };
        }
        let dock =
            Rect::from_center_size(pos2(space.center().x, r.bottom() - 54.), vec2(534., 56.));
        boxy(&p, dock, 16, BG, EDGE);
        let mut x = dock.left() + 8.;
        for (i, (name, w)) in [
            ("Move", 68.),
            ("Pen", 58.),
            ("Link", 60.),
            ("+ Note", 79.),
            ("+ Agent", 89.),
            ("Undo ink", 89.),
            ("Fit", 45.),
        ]
        .into_iter()
        .enumerate()
        {
            if button(ui, rect(x, dock.top() + 8., w, 40.), name, i == self.tool) {
                self.from = None;
                match i {
                    0..=2 => self.tool = i,
                    3 | 4 => {
                        let k = if i == 3 { 0 } else { 1 };
                        let v = (space.center() - origin) / z - vec2(127., 85.);
                        self.selected = Some(self.doc.nodes.len());
                        self.doc.nodes.push(Node {
                            title: if k == 0 { "Note" } else { "New agent" }.into(),
                            body: String::new(),
                            kind: k,
                            x: v.x,
                            y: v.y,
                        });
                        self.dirty = true;
                        self.tool = 0;
                    }
                    5 => {
                        self.doc.ink.pop();
                        self.dirty = true;
                    }
                    _ => {
                        if self.doc.nodes.is_empty() && self.doc.ink.is_empty() {
                            self.pan = Vec2::ZERO;
                            self.z = 1.;
                            continue;
                        }
                        let mut bounds = Rect::NOTHING;
                        for n in &self.doc.nodes {
                            bounds.extend_with(n_pos(n));
                            bounds.extend_with(n_pos(n) + vec2(254., 170.));
                        }
                        for line in &self.doc.ink {
                            for v in line {
                                bounds.extend_with(Pos2::from(*v));
                            }
                        }
                        self.z = (((space.width() - 90.) / bounds.width())
                            .min((space.height() - 170.) / bounds.height())
                            .clamp(0.38, 1.25))
                            / (space.width() / 850.).min(1.);
                        self.pan =
                            -bounds.center().to_vec2() * self.z * (space.width() / 850.).min(1.);
                    }
                }
            }
            x += w + 5.;
        }
        label(
            &p,
            pos2(space.center().x, dock.top() - 17.),
            Align2::CENTER_CENTER,
            if self.error {
                "Save failed"
            } else if self.tool == 2 {
                "Choose two cards in order. Repeat to unlink."
            } else if self.tool == 1 {
                "Drag on empty space to draw"
            } else {
                "Offline study    /    No requests sent"
            },
            13.,
            SUB,
            false,
        );
        if width > 0.1 {
            let x = r.width() - width;
            boxy(&p, rect(x, 62., 310., r.height() - 62.), 0, PANEL, EDGE);
            if let Some(i) = self.selected {
                let n = &mut self.doc.nodes[i];
                label(
                    &p,
                    pos2(x + 22., 101.),
                    Align2::LEFT_CENTER,
                    if n.kind == 0 { "Note" } else { "Agent details" },
                    20.,
                    WHITE,
                    true,
                );
                if button(ui, rect(x + 223., 83., 68., 35.), "Done", false) {
                    self.selected = None;
                }
                label(
                    &p,
                    pos2(x + 22., 158.),
                    Align2::LEFT_CENTER,
                    "Name",
                    14.,
                    SUB,
                    true,
                );
                self.dirty |= ui
                    .put(
                        rect(x + 22., 180., 262., 42.),
                        TextEdit::singleline(&mut n.title)
                            .font(FontId::proportional(17.))
                            .margin(10.),
                    )
                    .changed();
                label(
                    &p,
                    pos2(x + 22., 253.),
                    Align2::LEFT_CENTER,
                    if n.kind == 0 { "Text" } else { "Instructions" },
                    14.,
                    SUB,
                    true,
                );
                self.dirty |= ui
                    .put(
                        rect(x + 22., 275., 262., 145.),
                        TextEdit::multiline(&mut n.body)
                            .font(FontId::proportional(16.))
                            .margin(10.),
                    )
                    .changed();
                if button(
                    ui,
                    rect(x + 22., r.height() - 70., 138., 39.),
                    "Remove card",
                    false,
                ) {
                    self.doc.nodes.remove(i);
                    self.doc.links.retain(|&(a, b)| a != i && b != i);
                    for (a, b) in &mut self.doc.links {
                        if *a > i {
                            *a -= 1;
                        }
                        if *b > i {
                            *b -= 1;
                        }
                    }
                    self.selected = None;
                    self.from = None;
                    self.dirty = true;
                }
            }
        }
    }
}
fn n_pos(n: &Node) -> Pos2 {
    pos2(n.x, n.y)
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let time = ctx.input(|i| i.time);
        CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                if self.step < 3 {
                    self.intro(ui, r, time)
                } else {
                    self.board(ui, r, time)
                }
            });
        if self.dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.save_doc();
        }
        if !self.shot.is_empty() {
            self.frames += 1;
            ctx.request_repaint();
            if self.frames == 60 {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
            }
            let events = ctx.input(|i| i.events.clone());
            for e in &events {
                if let Event::Screenshot { image, .. } = e {
                    let out = fs::File::create(format!("{}.png", self.shot)).unwrap();
                    let mut enc =
                        png::Encoder::new(out, image.size[0] as u32, image.size[1] as u32);
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(png::BitDepth::Eight);
                    enc.write_header()
                        .unwrap()
                        .write_image_data(
                            &image
                                .pixels
                                .iter()
                                .flat_map(|c| c.to_array())
                                .collect::<Vec<_>>(),
                        )
                        .unwrap();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save_doc();
    }
}
fn main() -> eframe::Result {
    let shot = std::env::args()
        .nth(1)
        .filter(|s| matches!(s.as_str(), "intro" | "workspace" | "inspector"))
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1240., 760.])
            .with_min_inner_size([910., 590.]),
        ..Default::default()
    };
    eframe::run_native(
        "Folio Studio",
        options,
        Box::new(move |cc| {
            let mut fonts = FontDefinitions::default();
            let mut family = fonts.families[&FontFamily::Proportional].clone();
            for (name, file) in [("ui", "segoeui"), ("strong", "segoeuib")] {
                if let Ok(bytes) = fs::read(format!("C:/Windows/Fonts/{file}.ttf")) {
                    fonts
                        .font_data
                        .insert(name.into(), FontData::from_owned(bytes).into());
                    if name == "strong" {
                        family.insert(0, name.into());
                    } else {
                        fonts
                            .families
                            .get_mut(&FontFamily::Proportional)
                            .unwrap()
                            .insert(0, name.into());
                    }
                }
            }
            fonts
                .families
                .insert(FontFamily::Name("bold".into()), family);
            cc.egui_ctx.set_fonts(fonts);
            let path = PathBuf::from("U:/Personal TLDRAW/data/studio.json");
            fs::create_dir_all(path.parent().unwrap())?;
            let doc = if shot.is_empty() && path.exists() {
                serde_json::from_slice(&fs::read(&path)?)?
            } else {
                Doc::default()
            };
            let step = if shot == "intro" {
                2
            } else if path.exists() || !shot.is_empty() {
                3
            } else {
                0
            };
            let selected = if shot == "inspector" { Some(1) } else { None };
            Ok(Box::new(Studio {
                doc,
                path,
                step,
                selected,
                started: 0.,
                tool: 0,
                pan: Vec2::ZERO,
                z: 1.,
                from: None,
                run: None,
                shot,
                frames: 0,
                error: false,
                dirty: false,
            }))
        }),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Studio {
        Studio {
            doc: Doc::default(),
            path: std::env::temp_dir().join(format!("studio-test-{}.json", std::process::id())),
            step: 3,
            selected: None,
            started: 0.,
            tool: 0,
            pan: Vec2::ZERO,
            z: 1.,
            from: None,
            run: None,
            shot: String::new(),
            frames: 0,
            error: false,
            dirty: true,
        }
    }
    #[test]
    fn persistence() {
        let mut s = example();
        s.save_doc();
        assert!(!s.error);
        s.doc.nodes[1].body = "Three stars".into();
        s.dirty = true;
        s.save_doc();
        let d: Doc = serde_json::from_slice(&fs::read(&s.path).unwrap()).unwrap();
        assert_eq!(d.nodes[1].body, "Three stars");
        assert_eq!(d.links, vec![(0, 1), (1, 2)]);
        fs::remove_file(s.path).unwrap();
    }
    #[test]
    fn interaction() {
        let ctx = Context::default();
        let mut f = FontDefinitions::default();
        f.families.insert(
            FontFamily::Name("bold".into()),
            f.families[&FontFamily::Proportional].clone(),
        );
        ctx.set_fonts(f);
        let mut s = example();
        let frame = |s: &mut Studio, events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 1240., 760.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        s.board(ui, ui.max_rect(), 1.);
                    });
                },
            );
        };
        let click = |s: &mut Studio, pos: Pos2| {
            for pressed in [true, false] {
                frame(
                    s,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::default(),
                        },
                    ],
                );
            }
        };
        frame(&mut s, vec![]);
        frame(&mut s, vec![]);
        click(&mut s, pos2(620., 285.));
        assert_eq!(s.selected, Some(1));
        s.selected = None;
        frame(&mut s, vec![]);
        click(&mut s, pos2(546., 707.));
        assert_eq!(s.tool, 2);
        click(&mut s, pos2(320., 320.));
        click(&mut s, pos2(620., 285.));
        assert_eq!(s.doc.links, vec![(1, 2)]);
    }
}
