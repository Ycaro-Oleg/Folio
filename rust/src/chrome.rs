//! Chrome drawn over the board: top bar, zoom pill, tool dock, mode chip and undo banner.
//! The minimap (minimap.rs) and the empty-board onboarding (welcome.rs) are painted from here.
use super::*;
use theme::{Btn, Tone};
use ux::Zone;

/// What a dock entry does when clicked or run from the palette.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Act {
    /// Select a canvas tool; the value is stored in `App::tool`.
    Tool(usize),
    /// Add an item of this kind (SKETCH, NOTE…).
    Add(usize),
    /// The shape tool, remembering the last shape (rectangle, ellipse or arrow).
    Shapes,
    Import,
    Agent,
}
pub(crate) struct DockItem {
    pub icon: &'static str,
    pub name: &'static str,
    /// Second tooltip line, also shown in the mode chip for tools.
    pub hint: &'static str,
    /// Shortcut shown in tooltips and the palette, such as `V` or `Shift+1`.
    pub key: &'static str,
    pub act: Act,
}
/// The tool dock, one slice per group (groups are separated by a hairline).
/// To add a tool, append a `DockItem` here; the dock, its sliding indicator and the
/// command palette pick it up automatically.
pub(crate) const DOCK: &[&[DockItem]] = &[
    &[
        DockItem { icon: "mouse-pointer-2", name: "Select", hint: "Select, move and resize · drag on paper to marquee", key: "V", act: Act::Tool(tools::SELECT) },
        DockItem { icon: "hand", name: "Hand", hint: "Pan the board · or hold Space", key: "H", act: Act::Tool(tools::HAND) },
        DockItem { icon: "pencil", name: "Pen", hint: "Draw anywhere · inside a sketch it joins the sheet", key: "P", act: Act::Tool(tools::PEN) },
        DockItem { icon: "eraser", name: "Eraser", hint: "Erase whole strokes and shapes", key: "E", act: Act::Tool(tools::ERASER) },
    ],
    &[
        DockItem { icon: "square", name: "Shapes", hint: "R rectangle · O ellipse · A arrow", key: "R", act: Act::Shapes },
        DockItem { icon: "type", name: "Text", hint: "Click to place a label", key: "T", act: Act::Tool(tools::T_TEXT) },
        DockItem { icon: "frame", name: "Frame", hint: "Drag to frame an area · click for a default frame", key: "F", act: Act::Tool(tools::T_FRAME) },
        DockItem { icon: "link-2", name: "Link", hint: "Choose two items · repeat a pair to unlink", key: "L", act: Act::Tool(tools::LINK) },
    ],
    &[
        DockItem { icon: "sticky-note", name: "New note", hint: "Written context for your agents", key: "N", act: Act::Add(NOTE) },
        DockItem { icon: "notebook-pen", name: "New sketch", hint: "A sheet for drawing a prototype", key: "S", act: Act::Add(SKETCH) },
        DockItem { icon: "image-plus", name: "Import images", hint: "Or drop files, or paste with Ctrl+V", key: "", act: Act::Import },
    ],
];
const PAD: f32 = 8.;
const CELL: f32 = 40.;
const GAP: f32 = 4.;
const SEP: f32 = 17.;
const AGENT_W: f32 = 98.;

fn dock_width_full() -> f32 {
    let cells: f32 = DOCK
        .iter()
        .map(|g| g.len() as f32 * CELL + g.len().saturating_sub(1) as f32 * GAP)
        .sum();
    PAD * 2. + cells + SEP * DOCK.len() as f32 + AGENT_W
}

impl App {
    /// Dock scale: 1 normally, shrinking (not below 0.8) so the dock fits narrow boards.
    pub(crate) fn dock_scale(&self, r: Rect) -> f32 {
        ((self.viewport(r).width() - 24.) / dock_width_full()).clamp(0.8, 1.)
    }
    /// The floating tool dock at the bottom of the board.
    pub(crate) fn dock_rect(&self, r: Rect) -> Rect {
        let view = self.viewport(r);
        let k = self.dock_scale(r);
        Rect::from_center_size(pos2(view.center().x, r.bottom() - 44.), vec2(dock_width_full() * k, 40. * k + 16.))
    }
    /// Runs a dock entry (also used by the command palette).
    pub(crate) fn dock_action(&mut self, a: Act, ctx: &Context, _r: Rect) {
        self.reset();
        match a {
            Act::Tool(i) => self.set_tool(i),
            Act::Shapes => self.set_tool(tools::shape_tool(self.ed.shape)),
            Act::Add(kind) => {
                if let Err(e) = self.add(kind, ctx) {
                    self.notice = e;
                }
            }
            Act::Import => self.pick(ctx),
            Act::Agent => self.open_setup(false),
        }
    }
    /// Top bar, zoom control, tool dock, mode chip and undo banner, drawn over the board.
    pub(crate) fn chrome(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let th = t();
        let view = self.viewport(r);
        // Keyboard focus zones (Tab order): top bar, library, view, dock, then the board.
        ux::zone(ctx, Zone::View);
        self.welcome(ui, r, ctx);
        self.whats_new_card(ui, r, ctx);
        self.minimap(ui, r, ctx);
        ux::zone(ctx, Zone::TopBar);
        self.top_bar(ui, r, ctx, &th);
        ux::zone(ctx, Zone::View);
        self.zoom_pill(ui, view, r, &th);
        self.find_bar(ui, r, ctx);
        ux::zone(ctx, Zone::Dock);
        let dock = self.dock(ui, r, ctx, &th);
        self.mode_chip(ui, ctx, dock, &th);
        ux::zone(ctx, Zone::Board);
        // "<Agent> edited the board · Undo · Review" (agents feature, agent.rs).
        self.edit_banner(ui, view, ctx);
    }
    fn top_bar(&mut self, ui: &mut Ui, r: Rect, ctx: &Context, th: &theme::Theme) {
        let p = ui.painter().clone();
        let w = r.width();
        let bar = rr(0., 0., w, TOPBAR);
        p.add(
            epaint::Shadow {
                offset: [0, 2],
                blur: 12,
                spread: 0,
                color: fade(th.shadow, 0.22),
            }
            .as_shape(bar, 0),
        );
        p.rect_filled(bar, 0, th.surface);
        p.line_segment([pos2(0., TOPBAR - 0.5), pos2(w, TOPBAR - 0.5)], (1., th.line_soft));
        // Brand.
        let mark = rr(16., 15., 28., 28.);
        p.rect_filled(mark, 8, th.accent);
        icon(&p, mark.center(), "layers", 16., th.accent_ink);
        let brand = label(&p, pos2(53., 29.), Align2::LEFT_CENTER, "Folio", 19., th.ink, true);
        // Project breadcrumb (left of the library toggle, which library.rs draws at x = 278).
        let crumb_x = brand.right() + 17.;
        // The name ends before the switcher chevron: 12 px inset, 32 px for the chevron.
        let name = fit_text(ctx, &self.data.library.project, 14., true, 272. - crumb_x - 44.);
        let name_w = measure(ctx, &name, 14., true);
        let crumb = rr(crumb_x, 13., (name_w + 44.).min(272. - crumb_x), 32.);
        icon(&p, pos2(brand.right() + 9., 29.), "chevron-right", 13., th.faint);
        let tip = format!("{} / {}", self.data.library.group, self.data.library.project);
        let res = pill(ui, crumb, Id::new("crumb"), th, false, |p, b, _| {
            let clip = p.with_clip_rect(b.shrink2(vec2(6., 0.)));
            text(&clip, b.left_center() + vec2(12., 0.), &name, 14., th.ink, true);
            icon(p, b.right_center() - vec2(15., 0.), "chevrons-up-down", 13., th.muted);
        })
        .on_hover_ui(move |ui| theme::tip_ui(ui, &tip, "Switch project", "Ctrl+K"));
        if res.clicked() {
            self.open_palette("project ");
        }
        // Right cluster, from the far right.
        let new_term = rr(w - 157., 11., 139., 36.);
        if Btn::new("plus", "New terminal")
            .tone(Tone::Primary)
            .tip("New terminal")
            .hint("Claude Code, Codex, Gemini or a shell")
            .radius(12)
            .sizes(16., 14.)
            .show(ui, new_term)
            .clicked()
        {
            self.open_setup(false);
        }
        let gear = rr(new_term.left() - 42., 11., 36., 36.);
        if Btn::icon("settings")
            .tip("Settings")
            .hint("Theme, motion, interface scale and minimap")
            .key("Ctrl+,")
            .selected(false)
            .radius(11)
            .show(ui, gear)
            .clicked()
        {
            self.ux.settings = !self.ux.settings;
            self.ux.palette.open = false;
            self.ux.help = false;
        }
        self.ux.settings_anchor = Some(gear);
        if self.ux.settings {
            p.rect_stroke(gear, 11, Stroke::new(1.0_f32, th.line), StrokeKind::Inside);
        }
        let mode = rr(gear.left() - 40., 11., 36., 36.);
        let dark = self.ux.prefs.dark;
        if Btn::new("", "")
            .tip(if dark { "Switch to Paper" } else { "Switch to Night paper" })
            .hint("Also in Settings and Ctrl+K")
            .radius(11)
            .id("theme-toggle")
            .show(ui, mode)
            .clicked()
        {
            self.run_cmd(palette::Cmd::Theme, ctx, r);
        }
        // Sun and moon slide past each other inside the button.
        let k = motion::fade(ctx, Id::new("theme-icon"), self.ux.prefs.dark, 0.22);
        let clip = p.with_clip_rect(mode.shrink(3.));
        icon(&clip, mode.center() - vec2(0., 14. * k), "sun", 17., fade(t().ink, 1. - k));
        icon(&clip, mode.center() + vec2(0., 14. * (1. - k)), "moon", 16., fade(t().ink, k));
        let search = if w >= 1060. {
            rr(mode.left() - 10. - 184., 13., 184., 32.)
        } else {
            rr(mode.left() - 40., 11., 36., 36.)
        };
        let wide = search.width() > 40.;
        let res = pill(ui, search, Id::new("search"), th, wide, |p, b, _| {
            if wide {
                icon(p, b.left_center() + vec2(16., 0.), "search", 14., th.muted);
                text(p, b.left_center() + vec2(31., 0.), "Search", 13., th.muted, false);
                keys(p, b.right_center() - vec2(7., 0.), &["Ctrl", "K"], th);
            } else {
                icon(p, b.center(), "search", 17., th.ink);
            }
        })
        .on_hover_ui(|ui| theme::tip_ui(ui, "Command palette", "Every action, tool and project", "Ctrl+K"));
        if res.clicked() {
            self.open_palette("");
        }
        // Folder target pill.
        let (env, location) = if let Some((d, path)) = workspace::split(&self.data.folder) {
            (format!("WSL · {d}"), path)
        } else {
            ("Windows".into(), self.data.folder.clone())
        };
        let folder = location
            .rsplit(['/', char::from(92)])
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
        let left = 324.;
        let room = search.left() - 12. - left;
        if room > 96. {
            let env_w = measure(ctx, &env, 13., false);
            let dir_w = measure(ctx, &folder, 13., true);
            let want = 40. + env_w + 18. + dir_w + 14.;
            let pr = rr(left, 13., want.min(room).min(320.), 32.);
            let tip = format!("Project folder: {location}");
            let res = pill(ui, pr, Id::new("folder"), th, true, |p, b, _| {
                icon(p, b.left_center() + vec2(17., 0.), "folder-open", 15., th.accent);
                let clip = p.with_clip_rect(b.shrink2(vec2(10., 0.)));
                let x = b.left() + 33.;
                let er = label(&clip, pos2(x, b.center().y), Align2::LEFT_CENTER, &env, 13., th.muted, false);
                let sr = label(&clip, pos2(er.right() + 6., b.center().y), Align2::LEFT_CENTER, "/", 13., th.faint, false);
                let fit = (b.right() - 12. - sr.right() - 6.).max(0.);
                let shown = fit_text(p.ctx(), &folder, 13., true, fit);
                text(&clip, pos2(sr.right() + 6., b.center().y), &shown, 13., th.ink, true);
            })
            .on_hover_ui(move |ui| theme::tip_ui(ui, &tip, "New terminals start here. Click to change.", ""));
            if res.clicked() {
                self.open_setup(true);
            }
        }
    }
    fn zoom_pill(&mut self, ui: &mut Ui, view: Rect, r: Rect, th: &theme::Theme) {
        let p = ui.painter().clone();
        let zoom = rr(view.right() - 16. - 132., TOPBAR + 14., 132., 36.);
        elevated(&p, zoom, 18, th.surface, th.line_soft, 1);
        let y = zoom.top() + 4.;
        if Btn::icon("minus")
            .tip("Zoom out")
            .hint("Or scroll on the board")
            .radius(14)
            .sizes(15., 13.)
            .show(ui, rr(zoom.left() + 4., y, 28., 28.))
            .clicked()
        {
            self.zoom_to(self.z / 1.12);
        }
        let pct = format!("{}%", (self.z * 100.).round());
        if Btn::new("", &pct)
            .tip("Fit board")
            .key("Shift+1")
            .radius(10)
            .sizes(14., 13.)
            .id("zoom-fit")
            .show(ui, rr(zoom.left() + 35., y, 62., 28.))
            .clicked()
        {
            self.fit(r);
        }
        if Btn::icon("plus")
            .tip("Zoom in")
            .hint("Or scroll on the board")
            .radius(14)
            .sizes(15., 13.)
            .show(ui, rr(zoom.right() - 32., y, 28., 28.))
            .clicked()
        {
            self.zoom_to(self.z * 1.12);
        }
    }
    /// Dock cells in order, with the x of each group separator.
    fn dock_cells(&self, r: Rect) -> (Vec<(Rect, &'static DockItem)>, Vec<f32>) {
        let dock = self.dock_rect(r);
        let k = self.dock_scale(r);
        let (cell, gap, sep) = (CELL * k, GAP * k, SEP * k);
        let mut x = dock.left() + PAD * k;
        let (mut cells, mut seps) = (vec![], vec![]);
        for (g, group) in DOCK.iter().enumerate() {
            if g > 0 {
                seps.push(x + sep / 2. - gap / 2.);
                x += sep - gap;
            }
            for d in group.iter() {
                cells.push((rr(x, dock.top() + 8., cell, cell), d));
                x += cell + gap;
            }
        }
        (cells, seps)
    }
    /// Screen rect of a dock tool by name (for tests and scripted captures).
    pub(crate) fn dock_cell(&self, r: Rect, name: &str) -> Option<Rect> {
        self.dock_cells(r).0.into_iter().find(|(_, d)| d.name == name).map(|(c, _)| c)
    }
    fn dock(&mut self, ui: &mut Ui, r: Rect, ctx: &Context, th: &theme::Theme) -> Rect {
        let p = ui.painter().clone();
        let dock = self.dock_rect(r);
        elevated(&p, dock, 28, th.surface, th.line_soft, 1);
        let (cells, seps) = self.dock_cells(r);
        for sx in seps {
            p.line_segment([pos2(sx, dock.top() + 16.), pos2(sx, dock.bottom() - 16.)], (1., th.line_soft));
        }
        let shaping = tools::shape_kind(self.tool).is_some();
        let active = cells
            .iter()
            .find(|(_, d)| d.act == Act::Tool(self.tool) || (shaping && d.act == Act::Shapes))
            .map(|(b, _)| *b);
        // One accent pill slides to the active tool.
        let seen = motion::fade(ctx, Id::new("dock-ind-on"), active.is_some(), 0.12);
        if let Some(a) = active {
            let gx = motion::glide(ctx, Id::new("dock-ind"), a.left(), 0.2);
            let ind = Rect::from_min_size(pos2(gx, a.top()), a.size());
            p.rect_filled(ind, 14, fade(th.accent, seen));
            p.rect_stroke(ind, 14, Stroke::new(1.0_f32, fade(Color32::WHITE, 0.08 * seen)), StrokeKind::Inside);
        }
        let mut clicked = None;
        for (b, d) in &cells {
            let on = active == Some(*b);
            // The pen shows the highlighter while it is chosen; Shapes shows the last shape.
            let glyph = match d.act {
                Act::Tool(tools::PEN) if self.ed.pen.marker => "highlighter",
                Act::Shapes => model::glyph(self.ed.shape),
                _ => d.icon,
            };
            if Btn::icon(glyph)
                .tip(d.name)
                .hint(d.hint)
                .key(d.key)
                .selected(on)
                .radius(14)
                .id(("dock", d.name))
                .show(ui, *b)
                .clicked()
            {
                clicked = Some(d.act);
            }
        }
        let k = self.dock_scale(r);
        let last = cells.last().map_or(dock.left() + PAD * k, |(c, _)| c.right() + GAP * k);
        let sx = last + SEP * k / 2. - GAP * k / 2.;
        p.line_segment([pos2(sx, dock.top() + 16.), pos2(sx, dock.bottom() - 16.)], (1., th.line_soft));
        if Btn::new("square-terminal", "Agent")
            .tone(Tone::Primary)
            .tip("New terminal")
            .hint("Claude Code, Codex, Gemini or a shell")
            .radius(14)
            .sizes(16., 14.)
            .show(ui, rr(dock.right() - (PAD + AGENT_W) * k, dock.top() + 8., AGENT_W * k, CELL * k))
            .clicked()
        {
            clicked = Some(Act::Agent);
        }
        if let Some(a) = clicked {
            self.dock_action(a, ctx, r);
        }
        dock
    }
    /// Whether the mode chip above the dock is showing (toasts stack above it).
    pub(crate) fn mode_hint(&self) -> Option<&'static DockItem> {
        if self.tool == 0 {
            return None;
        }
        DOCK.iter()
            .flat_map(|g| g.iter())
            .find(|d| d.act == Act::Tool(self.tool) || (tools::shape_kind(self.tool).is_some() && d.act == Act::Shapes))
    }
    fn mode_chip(&mut self, ui: &mut Ui, ctx: &Context, dock: Rect, th: &theme::Theme) {
        let Some(d) = self.mode_hint() else {
            let _ = motion::fade(ctx, Id::new("chip"), false, 0.12);
            return;
        };
        let k = motion::fade(ctx, Id::new("chip"), true, 0.16);
        let message = if self.tool == 2 && !self.notice.is_empty() {
            self.notice.clone()
        } else {
            d.hint.to_string()
        };
        let msg = short(&message, 64);
        let name_w = measure(ctx, d.name, 13., true);
        let msg_w = measure(ctx, &msg, 13., false);
        let w = 16. + 18. + 8. + name_w + 10. + msg_w + 14. + 30. + 10.;
        let rect = Rect::from_center_size(
            pos2(dock.center().x, dock.top() - 12. - 17. + (1. - k) * 8.),
            vec2(w, 34.),
        );
        let res = ui
            .interact(rect, Id::new("mode-chip"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_ui(|ui| theme::tip_ui(ui, "Leave this mode", "Back to Select", "Esc"));
        ux::stop(ui, &res);
        let p = ui.painter().clone();
        let hover = motion::fade(ctx, Id::new("chip-h"), res.hovered(), 0.1);
        p.add(shadow(1).as_shape(rect, 17));
        p.rect(
            rect,
            17,
            fade(mix(th.raised, th.surface, hover), k),
            Stroke::new(1.0_f32, fade(th.line_soft, k)),
            StrokeKind::Inside,
        );
        let mut x = rect.left() + 16.;
        icon(&p, pos2(x + 9., rect.center().y), d.icon, 15., fade(th.accent, k));
        x += 26.;
        let nr = label(&p, pos2(x, rect.center().y), Align2::LEFT_CENTER, d.name, 13., fade(th.ink, k), true);
        label(&p, pos2(nr.right() + 10., rect.center().y), Align2::LEFT_CENTER, &msg, 13., fade(th.muted, k), false);
        keys(&p, rect.right_center() - vec2(10., 0.), &["Esc"], th);
        if res.has_focus() {
            focus_ring(&p, rect, 17, th.accent);
        }
        if res.clicked() {
            self.reset();
        }
    }
}

/// A pill-shaped button with custom content: hover tint, press, focus ring and pointer cursor.
pub(crate) fn pill(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    th: &theme::Theme,
    framed: bool,
    content: impl FnOnce(&Painter, Rect, f32),
) -> Response {
    let res = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    ux::stop(ui, &res);
    let ctx = ui.ctx().clone();
    let hover = motion::fade(&ctx, id.with("h"), res.hovered() || res.has_focus(), 0.11);
    let down = motion::fade(&ctx, id.with("d"), res.is_pointer_button_down_on(), 0.07);
    let b = r.shrink2(r.size() * 0.012 * down);
    let rad = (b.height() / 2.) as u8;
    let p = ui.painter().clone();
    if framed {
        p.rect(
            b,
            rad,
            mix(th.sunken, th.hover, hover * 0.8),
            Stroke::new(1.0_f32, mix(th.line_soft, th.line, hover)),
            StrokeKind::Inside,
        );
    } else {
        p.rect_filled(b, rad.min(11), fade(th.tint_hover, hover));
    }
    if down > 0. {
        p.rect_filled(b, rad, fade(th.tint_press, down * 0.6));
    }
    if res.has_focus() {
        focus_ring(&p, b, rad, th.accent);
    }
    content(&p, b, hover);
    res
}

/// Truncates `s` with an ellipsis so it fits in `max_w` points.
pub(crate) fn fit_text(ctx: &Context, s: &str, size: f32, bold: bool, max_w: f32) -> String {
    if measure(ctx, s, size, bold) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let cut: String = chars[..n].iter().collect::<String>() + "…";
        if measure(ctx, &cut, size, bold) <= max_w {
            return cut;
        }
    }
    "…".into()
}
