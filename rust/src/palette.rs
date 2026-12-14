//! Command palette (Ctrl+K, or Ctrl+Shift+P inside a terminal) with fuzzy search.
use super::*;
use chrome::{Act, DOCK};

/// Scores `query` as a subsequence of `text`. Returns the score and the matched char indices.
///
/// Rewards matches at word starts and runs of consecutive letters, penalizes gaps.
/// Case-insensitive. An empty query matches everything with score 0.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some((0, vec![]));
    }
    let chars: Vec<char> = text.chars().collect();
    let low: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let n = chars.len();
    if q.len() > n {
        return None;
    }
    let start = |j: usize| {
        j == 0
            || !chars[j - 1].is_alphanumeric()
            || (chars[j - 1].is_lowercase() && chars[j].is_uppercase())
    };
    let base = |j: usize| 16 + if start(j) { 24 } else { 0 } + if j == 0 { 8 } else { 0 };
    // best[i][j]: best score with q[i] matched at text[j], plus the previous match index.
    let mut best: Vec<Vec<Option<(i32, usize)>>> = vec![vec![None; n]; q.len()];
    for j in 0..n {
        if low[j] == q[0] {
            best[0][j] = Some((base(j) - j.min(12) as i32, usize::MAX));
        }
    }
    for i in 1..q.len() {
        // Running best of (score + k + 1) over k <= j - 2, for gap penalties of 1 per skipped char.
        let mut gap: Option<(i32, usize)> = None;
        for j in 1..n {
            if j >= 2 {
                if let Some((s, _)) = best[i - 1][j - 2] {
                    let v = s + (j - 2) as i32 + 1;
                    if gap.is_none_or(|(g, _)| v > g) {
                        gap = Some((v, j - 2));
                    }
                }
            }
            if low[j] != q[i] {
                continue;
            }
            let consecutive = best[i - 1][j - 1].map(|(s, _)| (s + 18, j - 1));
            let skipped = gap.map(|(g, k)| (g - j as i32, k));
            let pick = match (consecutive, skipped) {
                (Some(a), Some(b)) => Some(if a.0 >= b.0 { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((s, k)) = pick {
                best[i][j] = Some((s + base(j), k));
            }
        }
    }
    let last = q.len() - 1;
    let (mut j, (score, _)) = best[last]
        .iter()
        .enumerate()
        .filter_map(|(j, v)| v.map(|v| (j, v)))
        .max_by_key(|(j, (s, _))| (*s, std::cmp::Reverse(*j)))?;
    let mut idx = vec![0; q.len()];
    for i in (0..q.len()).rev() {
        idx[i] = j;
        j = best[i][j].map(|(_, k)| k).unwrap_or(usize::MAX);
    }
    let bonus = if low.iter().collect::<String>().starts_with(&q.iter().collect::<String>()) {
        30
    } else {
        0
    };
    Some((score + bonus - (n as i32) / 6, idx))
}

/// Something the palette can run.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    Dock(Act),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Theme,
    Sidebar,
    FlipSidebar,
    Motion,
    Minimap,
    Help,
    Settings,
    Paste,
    ProjectFolder,
    NewProject,
    NewFolder,
    OpenProject(usize),
    Arrange(tools::Arrange),
    Undo,
    Redo,
    Duplicate,
    Delete,
    SelectAll,
    Front,
    Back,
    Fit,
    ZoomSelection,
    Grid,
    /// Interface scale: one step bigger (1), smaller (-1) or back to 100% (0).
    Scale(i8),
    WhatsNew,
    Library(library::LibCmd),
    NewCrew,
    ExportSelection,
    CopyImage,
    /// Frames and find (frame.rs, find.rs).
    NewFrame,
    FrameSelection,
    NextFrame,
    GoFrame(u64),
    Find,
}
pub struct Entry {
    pub cmd: Cmd,
    pub title: String,
    pub group: &'static str,
    pub icon: &'static str,
    pub key: &'static str,
    /// Extra search words that are not shown.
    pub words: String,
}
#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    pub sel: usize,
    top: usize,
}
const ROW: f32 = 40.;
const ROWS: usize = 8;

/// Ranks entries for a query. Every whitespace-separated token must match the title or the
/// hidden words. Returns (entry index, score, highlighted title chars), best first.
pub fn rank(entries: &[Entry], query: &str) -> Vec<(usize, i32, Vec<usize>)> {
    let tokens: Vec<&str> = query.split_whitespace().collect();
    let mut out = vec![];
    'entries: for (i, e) in entries.iter().enumerate() {
        let mut score = 0;
        let mut marks = vec![];
        for tok in &tokens {
            if let Some((s, idx)) = fuzzy(tok, &e.title) {
                score += s;
                marks.extend(idx);
            } else if let Some((s, _)) = fuzzy(tok, &e.words) {
                score += s / 2;
            } else {
                continue 'entries;
            }
        }
        marks.sort_unstable();
        marks.dedup();
        out.push((i, score, marks));
    }
    out.sort_by_key(|(i, s, _)| (std::cmp::Reverse(*s), *i));
    out
}

impl App {
    /// Every command the palette offers right now.
    pub(crate) fn commands(&self) -> Vec<Entry> {
        let mut v = vec![];
        let mut add = |cmd, title: String, group, icon, key, words: &str| {
            v.push(Entry {
                cmd,
                title,
                group,
                icon,
                key,
                words: words.into(),
            })
        };
        for (g, group) in DOCK.iter().enumerate() {
            for d in group.iter() {
                let title = match d.act {
                    Act::Tool(_) => format!("{} tool", d.name),
                    _ => d.name.to_string(),
                };
                let label = ["Tools", "Create", "View"].get(g).copied().unwrap_or("Tools");
                add(Cmd::Dock(d.act), title, label, d.icon, d.key, d.hint);
            }
        }
        add(
            Cmd::Dock(Act::Agent),
            "New agent terminal".into(),
            "Create",
            "square-terminal",
            "",
            "claude codex gemini shell powershell bash wsl cli",
        );
        // Each shape on its own, besides the dock's Shapes button (which remembers the last one).
        for (tool, name, icon, key, words) in [
            (tools::T_RECT, "Rectangle tool", "square", "R", "shape box frame"),
            (tools::T_ELLIPSE, "Ellipse tool", "circle", "O", "shape circle oval"),
            (tools::T_ARROW, "Arrow tool", "move-up-right", "A", "shape line connector"),
        ] {
            add(Cmd::Dock(Act::Tool(tool)), name.into(), "Tools", icon, key, words);
        }
        add(Cmd::NewCrew, "New crew".into(), "Create", "users", "", "team planner builder reviewer agents template");
        add(Cmd::NewFrame, "New frame".into(), "Create", "frame", "", "region section area group title");
        add(Cmd::FrameSelection, "Frame selection".into(), "Create", "square-dashed", "Ctrl+Alt+F", "wrap group section region");
        add(Cmd::Paste, "Paste screenshot".into(), "Create", "clipboard", "Ctrl+V", "image clipboard");
        for (a, title, icon, key, words) in self.arrange_commands() {
            add(Cmd::Arrange(a), title, "Arrange", icon, key, words);
        }
        add(Cmd::Undo, "Undo".into(), "Edit", "undo-2", "Ctrl+Z", "back revert");
        add(Cmd::Redo, "Redo".into(), "Edit", "redo-2", "Ctrl+Y", "again forward");
        add(Cmd::Duplicate, "Duplicate selection".into(), "Edit", "copy", "Ctrl+D", "clone copy");
        add(Cmd::Delete, "Delete selection".into(), "Edit", "trash-2", "Del", "remove erase");
        add(Cmd::SelectAll, "Select all".into(), "Edit", "box-select", "Ctrl+A", "everything");
        add(Cmd::Front, "Bring to front".into(), "Edit", "bring-to-front", "]", "order raise top");
        add(Cmd::Back, "Send to back".into(), "Edit", "send-to-back", "[", "order lower bottom");
        add(Cmd::Fit, "Fit board".into(), "View", "maximize", "Shift+1", "zoom all overview");
        add(Cmd::ZoomSelection, "Zoom to selection".into(), "View", "focus", "Shift+2", "frame selected");
        add(Cmd::Find, "Find on canvas".into(), "View", "search", "Ctrl+F", "search text label title name note");
        add(Cmd::NextFrame, "Go to next frame".into(), "View", "frame", "Shift+F", "jump navigate section region");
        for (id, name) in self.frames_in_order() {
            add(Cmd::GoFrame(id), format!("Go to frame: {name}"), "Frames", "frame", "", "jump navigate section region");
        }
        add(Cmd::ZoomIn, "Zoom in".into(), "View", "zoom-in", "", "bigger magnify");
        add(Cmd::ZoomOut, "Zoom out".into(), "View", "zoom-out", "", "smaller");
        add(Cmd::ZoomReset, "Zoom to 100%".into(), "View", "scan-search", "", "actual size reset");
        add(
            Cmd::Grid,
            if self.ed.grid { "Turn grid snap off" } else { "Turn grid snap on" }.into(),
            "View",
            "grid-3x3",
            "Ctrl+'",
            "snap align grid",
        );
        let hidden = self.data.library.hidden;
        add(
            Cmd::Sidebar,
            if hidden { "Show library" } else { "Hide library" }.into(),
            "View",
            if self.data.library.right { "panel-right" } else { "panel-left" },
            "",
            "sidebar projects panel toggle",
        );
        add(
            Cmd::FlipSidebar,
            format!("Move library to the {}", if self.data.library.right { "left" } else { "right" }),
            "View",
            "panels-top-left",
            "",
            "sidebar side swap",
        );
        let pm = self.ux.prefs.minimap;
        add(Cmd::Minimap, if pm { "Hide minimap" } else { "Show minimap" }.into(), "View", "map", "", "overview navigator");
        let dark = self.ux.prefs.dark;
        add(
            Cmd::Theme,
            if dark { "Switch to Paper" } else { "Switch to Night paper" }.into(),
            "Appearance",
            if dark { "sun" } else { "moon" },
            "",
            "theme dark light mode night day appearance",
        );
        let reduced = self.ux.reduced();
        add(
            Cmd::Motion,
            if reduced { "Turn animations on" } else { "Reduce motion" }.into(),
            "Appearance",
            "accessibility",
            "",
            "animation motion accessibility calm",
        );
        add(Cmd::Scale(1), "Bigger interface".into(), "Appearance", "a-large-small", "Ctrl+=", "interface scale zoom ui larger text");
        add(Cmd::Scale(-1), "Smaller interface".into(), "Appearance", "a-large-small", "Ctrl+-", "interface scale zoom ui text");
        add(Cmd::Scale(0), "Reset interface scale".into(), "Appearance", "scaling", "Ctrl+0", "interface 100% default");
        add(Cmd::Help, "Keyboard shortcuts".into(), "Help", "keyboard", "?", "help keys hotkeys cheatsheet");
        add(Cmd::WhatsNew, "What's new in 2.0".into(), "Help", "sparkles", "", "release notes changes features");
        add(Cmd::Settings, "Settings".into(), "Folio", "settings", "Ctrl+,", "preferences options");
        add(
            Cmd::ProjectFolder,
            "Project folder…".into(),
            "Project",
            "folder-open",
            "",
            "directory working cwd target windows wsl repository root",
        );
        add(Cmd::NewProject, "New project…".into(), "Project", "plus", "", "board create");
        add(Cmd::NewFolder, "New folder…".into(), "Project", "folder-plus", "", "group create");
        use library::LibCmd;
        add(Cmd::Library(LibCmd::Find), "Find a project".into(), "Project", "search", "Ctrl+P", "search library jump");
        add(Cmd::Library(LibCmd::Rename), "Rename project".into(), "Project", "pencil", "F2", "name title");
        add(Cmd::Library(LibCmd::ExportPng), "Export PNG…".into(), "Project", "image-down", "", "image picture save share");
        if !self.ed.selected.is_empty() {
            add(Cmd::ExportSelection, "Export selection as PNG…".into(), "Project", "crop", "Ctrl+Shift+E", "image picture save share selected");
        }
        let copy = if self.ed.selected.is_empty() { "Copy board as image" } else { "Copy selection as image" };
        add(Cmd::CopyImage, copy.into(), "Project", "clipboard-copy", "Ctrl+Shift+C", "picture png clipboard share screenshot");
        add(Cmd::Library(LibCmd::ExportBundle), "Export .folio…".into(), "Project", "package", "", "bundle file share backup");
        add(Cmd::Library(LibCmd::Import), "Import .folio…".into(), "Project", "package-open", "", "bundle file open load");
        add(Cmd::Library(LibCmd::Trash), "Move project to trash…".into(), "Project", "trash-2", "", "delete remove");
        if !self.data.library.trash.is_empty() {
            add(Cmd::Library(LibCmd::ShowTrash), "Show trash".into(), "Project", "archive-restore", "", "deleted restore recover");
        }
        for (i, page) in self.data.library.others.iter().enumerate() {
            add(
                Cmd::OpenProject(i),
                page.project.clone(),
                "Go to project",
                "panels-top-left",
                "",
                &format!("project open switch {}", page.group),
            );
        }
        v
    }
    pub(crate) fn open_palette(&mut self, query: &str) {
        let p = &mut self.ux.palette;
        p.open = true;
        p.query = query.into();
        p.sel = 0;
        p.top = 0;
        self.ux.help = false;
        self.ux.settings = false;
    }
    /// Runs a palette command through the same App methods the buttons use.
    pub(crate) fn run_cmd(&mut self, cmd: Cmd, ctx: &Context, r: Rect) {
        match cmd {
            Cmd::Dock(a) => self.dock_action(a, ctx, r),
            Cmd::ZoomIn => self.zoom_to(self.z * 1.2),
            Cmd::ZoomOut => self.zoom_to(self.z / 1.2),
            Cmd::ZoomReset => self.zoom_to(1.),
            Cmd::Theme => {
                self.ux.prefs.dark = !self.ux.prefs.dark;
                self.ux.save();
                self.sync_theme(ctx);
            }
            Cmd::Sidebar => {
                self.data.library.hidden = !self.data.library.hidden;
                self.dirty = true;
                self.fit(r);
            }
            Cmd::FlipSidebar => {
                self.data.library.right = !self.data.library.right;
                self.dirty = true;
            }
            Cmd::Motion => {
                self.ux.prefs.motion = if self.ux.reduced() { 2 } else { 1 };
                self.ux.save();
            }
            Cmd::Minimap => {
                self.ux.prefs.minimap = !self.ux.prefs.minimap;
                self.ux.save();
            }
            Cmd::Help => self.ux.help = true,
            Cmd::Settings => self.ux.settings = true,
            Cmd::Paste => self.paste_image(ctx, true),
            Cmd::Arrange(a) => self.arrange(a),
            Cmd::NewCrew => self.new_crew(ctx),
            Cmd::ProjectFolder => self.open_setup(true),
            Cmd::NewProject | Cmd::NewFolder => {
                let folder = cmd == Cmd::NewFolder;
                self.lib.group = if folder {
                    String::new()
                } else {
                    self.data.library.group.clone()
                };
                self.lib.edit.clear();
                self.reset();
                self.dialog = Some(Dialog::Create(folder));
            }
            Cmd::OpenProject(i) => {
                if let Some(id) = self.data.library.others.get(i).map(|p| p.id) {
                    self.open(id, ctx)
                }
            }
            // The same App methods the board keys use (tools.rs `shortcuts`).
            Cmd::Undo => self.undo(ctx, false),
            Cmd::Redo => self.undo(ctx, true),
            Cmd::Duplicate => self.duplicate(ctx),
            Cmd::Delete => self.delete_selected(),
            Cmd::SelectAll => {
                self.ed.selected = self.data.items.iter().map(|o| o.id).collect();
                self.focus = None;
            }
            Cmd::Front => self.restack(true),
            Cmd::Back => self.restack(false),
            Cmd::Fit => self.fit(r),
            Cmd::ZoomSelection => self.zoom_selection(r),
            Cmd::Grid => {
                self.ed.grid = !self.ed.grid;
                self.notice = if self.ed.grid { "Grid snap on · Ctrl+' to turn off" } else { "Grid snap off" }.into();
            }
            Cmd::Scale(d) => {
                let step = self.ux.prefs.scale_step() as i32;
                let to = if d == 0 { 1 } else { (step + d as i32).clamp(0, ux::SCALES.len() as i32 - 1) };
                self.set_scale(ctx, to as usize, true);
            }
            Cmd::WhatsNew => self.ux.whats_new = true,
            Cmd::Library(c) => self.library_cmd(c, ctx, r),
            Cmd::ExportSelection => self.export_selection(ctx),
            Cmd::CopyImage => self.copy_image(ctx),
            Cmd::NewFrame => self.new_frame(),
            Cmd::FrameSelection => self.frame_selection(),
            Cmd::NextFrame => self.next_frame(r),
            Cmd::GoFrame(id) => self.go_frame(id, r),
            Cmd::Find => self.open_find(),
        }
    }
    /// Zooms around the center of the visible board.
    pub(crate) fn zoom_to(&mut self, z: f32) {
        let z = z.clamp(0.28, 2.);
        self.pan *= z / self.z;
        self.z = z;
    }
    pub(crate) fn palette_ui(&mut self, ctx: &Context, r: Rect) {
        let open = self.ux.palette.open && self.dialog.is_none();
        let th = t();
        let veil = motion::fade(ctx, Id::new("palette-veil"), open, if open { 0.14 } else { 0.1 });
        if veil > 0. {
            ctx.layer_painter(LayerId::new(Order::Middle, Id::new("palette-veil")))
                .rect_filled(r, 0, fade(th.veil, 0.6 * veil));
        }
        let w = (r.width() - 48.).min(600.);
        let entries = if open { self.commands() } else { vec![] };
        let results = rank(&entries, &self.ux.palette.query);
        let n = results.len();
        let rows = n.clamp(1, ROWS);
        let h = 56. + 9. + rows as f32 * ROW + 8. + 38.;
        let top = r.top() + (r.height() * 0.15).max(64.);
        let rect = Rect::from_min_size(pos2(r.center().x - w / 2., top), vec2(w, h));
        let mut run = None;
        if open {
            // Keyboard navigation happens before the text field sees the keys. Tab and
            // Shift+Tab arrive through the focus hook (ux.rs) and move the selection here.
            let tabs: Vec<bool> = self
                .ux
                .nav
                .iter()
                .filter_map(|n| match n {
                    ux::Nav::Tab(back) => Some(*back),
                    _ => None,
                })
                .collect();
            self.ux.nav.retain(|n| !matches!(n, ux::Nav::Tab(_)));
            let (up, down, enter, page_up, page_down) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp) | tabs.iter().any(|b| *b),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown) | tabs.iter().any(|b| !*b),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::PageUp),
                    i.consume_key(Modifiers::NONE, Key::PageDown),
                )
            });
            let p = &mut self.ux.palette;
            if n > 0 {
                p.sel = p.sel.min(n - 1);
                if down {
                    p.sel = (p.sel + 1) % n;
                }
                if up {
                    p.sel = (p.sel + n - 1) % n;
                }
                if page_down {
                    p.sel = (p.sel + ROWS).min(n - 1);
                }
                if page_up {
                    p.sel = p.sel.saturating_sub(ROWS);
                }
                if enter {
                    run = Some(entries[results[p.sel].0].cmd);
                }
            }
            let wheel = self.ux.scroll.y;
            if wheel.abs() > 0.5 && n > ROWS {
                let steps = (wheel / ROW).round() as i32;
                let steps = if steps == 0 { wheel.signum() as i32 } else { steps };
                p.top = (p.top as i32 - steps).clamp(0, (n - ROWS) as i32) as usize;
            } else {
                if p.sel < p.top {
                    p.top = p.sel;
                }
                if p.sel >= p.top + ROWS {
                    p.top = p.sel + 1 - ROWS;
                }
            }
            p.top = p.top.min(n.saturating_sub(ROWS));
            if ctx.input(|i| i.pointer.any_pressed())
                && ctx.pointer_interact_pos().is_some_and(|q| !rect.contains(q))
            {
                p.open = false;
            }
            let pointer_moved = ctx.input(|i| i.pointer.delta() != Vec2::ZERO);
            Area::new(Id::new("palette"))
                .order(Order::Foreground)
                .fixed_pos(rect.min)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    let painter = ui.painter().clone();
                    elevated(&painter, rect, 16, th.raised, th.line_soft, 3);
                    // Search field.
                    let field = Rect::from_min_size(rect.min, vec2(w, 56.));
                    icon(&painter, field.left_center() + vec2(24., 0.), "search", 18., th.muted);
                    let esc = keys(&painter, field.right_center() - vec2(18., 0.), &["Esc"], &th);
                    let edit = Rect::from_min_max(
                        field.min + vec2(46., 14.),
                        pos2(esc.left() - 12., field.bottom() - 14.),
                    );
                    let res = ui.put(
                        edit,
                        TextEdit::singleline(&mut p.query)
                            .frame(false)
                            .font(font(16., false))
                            .text_color(th.ink)
                            .margin(Margin::ZERO)
                            .hint_text(
                                RichText::new("Search commands, tools and projects")
                                    .color(th.faint)
                                    .size(16.),
                            )
                            .desired_width(edit.width()),
                    );
                    if !res.has_focus() {
                        res.request_focus();
                    }
                    if res.changed() {
                        p.sel = 0;
                        p.top = 0;
                    }
                    painter.line_segment(
                        [field.left_bottom() + vec2(14., 0.), field.right_bottom() - vec2(14., 0.)],
                        (1., th.line_soft),
                    );
                    // Results.
                    let list = Rect::from_min_size(field.left_bottom() + vec2(8., 8.), vec2(w - 16., rows as f32 * ROW));
                    if n == 0 {
                        label(
                            &painter,
                            list.center() - vec2(0., 2.),
                            Align2::CENTER_CENTER,
                            &format!("No commands match \u{201c}{}\u{201d}", short(p.query.trim(), 28)),
                            14.,
                            th.muted,
                            false,
                        );
                    } else {
                        let rel = (p.sel.saturating_sub(p.top)) as f32 * ROW;
                        let hy = motion::glide(ui.ctx(), Id::new("palette-hl"), rel, 0.09);
                        let hl = Rect::from_min_size(list.min + vec2(0., hy.clamp(0., (rows - 1) as f32 * ROW)), vec2(list.width(), ROW));
                        painter.rect_filled(hl, 10, th.accent_soft);
                        painter.rect_filled(
                            Rect::from_min_size(hl.min + vec2(0., 10.), vec2(3., ROW - 20.)),
                            2,
                            th.accent,
                        );
                        let clip = painter.with_clip_rect(list.expand2(vec2(0., 1.)));
                        for (row, (ei, _, marks)) in results.iter().enumerate().skip(p.top).take(ROWS) {
                            let e = &entries[*ei];
                            let rr = Rect::from_min_size(
                                list.min + vec2(0., (row - p.top) as f32 * ROW),
                                vec2(list.width(), ROW),
                            );
                            let hit = ui
                                .interact(rr, Id::new(("palette-row", row)), Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if hit.hovered() && pointer_moved {
                                p.sel = row;
                            }
                            if hit.clicked() {
                                run = Some(e.cmd);
                            }
                            let selected = row == p.sel;
                            let tile = Rect::from_center_size(rr.left_center() + vec2(26., 0.), vec2(28., 28.));
                            clip.rect_filled(tile, 8, if selected { th.raised } else { th.sunken });
                            icon(&clip, tile.center(), e.icon, 15., if selected { th.accent } else { th.muted });
                            let mut job = text::LayoutJob::default();
                            for (ci, ch) in e.title.chars().enumerate() {
                                let hot = marks.binary_search(&ci).is_ok();
                                job.append(
                                    &ch.to_string(),
                                    0.,
                                    TextFormat {
                                        font_id: font(14., hot),
                                        color: if hot { th.accent } else { th.ink },
                                        ..Default::default()
                                    },
                                );
                            }
                            let galley = ui.fonts(|f| f.layout_job(job));
                            clip.galley(
                                pos2(tile.right() + 12., rr.center().y - galley.size().y / 2.),
                                galley,
                                th.ink,
                            );
                            let ks = split_keys(e.key);
                            if ks.is_empty() {
                                label(&clip, rr.right_center() - vec2(14., 0.), Align2::RIGHT_CENTER, e.group, 12., th.muted, false);
                            } else {
                                keys(&clip, rr.right_center() - vec2(12., 0.), &ks, &th);
                            }
                        }
                        if n > ROWS {
                            // Scroll indicator.
                            let track = Rect::from_min_size(pos2(rect.right() - 5., list.top() + 4.), vec2(2., list.height() - 8.));
                            let k = ROWS as f32 / n as f32;
                            let off = p.top as f32 / n as f32;
                            painter.rect_filled(
                                Rect::from_min_size(track.min + vec2(0., track.height() * off), vec2(2., track.height() * k)),
                                1,
                                th.line,
                            );
                        }
                    }
                    // Footer hints.
                    let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 38.), rect.max);
                    painter.line_segment([foot.left_top() + vec2(14., 0.), foot.right_top() - vec2(14., 0.)], (1., th.line_soft));
                    let mut x = foot.left() + 16.;
                    for (ks, what) in [
                        (&["icon:arrow-up", "icon:arrow-down"][..], "Navigate"),
                        (&["icon:corner-down-left"][..], "Run"),
                        (&["Esc"][..], "Close"),
                    ] {
                        let kr = keys(&painter, pos2(x + keys_width(ui.ctx(), ks), foot.center().y), ks, &th);
                        let tr = label(&painter, pos2(kr.right() + 7., foot.center().y), Align2::LEFT_CENTER, what, 12., th.muted, false);
                        x = tr.right() + 18.;
                    }
                    label(
                        &painter,
                        foot.right_center() - vec2(16., 0.),
                        Align2::RIGHT_CENTER,
                        &format!("{n} {}", if n == 1 { "command" } else { "commands" }),
                        12.,
                        th.muted,
                        false,
                    );
                });
        }
        let fx_layers = [LayerId::new(Order::Foreground, Id::new("palette"))];
        let mut fx = std::mem::take(&mut self.ux.palette_fx);
        fx.run(ctx, "palette-fx", open, rect.center() - vec2(0., rect.height() * 0.3), &fx_layers, 0.97, 0.14, 0.1);
        self.ux.palette_fx = fx;
        if let Some(cmd) = run {
            self.ux.palette.open = false;
            self.ux.palette.query.clear();
            self.run_cmd(cmd, ctx, r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(title: &str, words: &str) -> Entry {
        Entry {
            cmd: Cmd::Help,
            title: title.into(),
            group: "",
            icon: "",
            key: "",
            words: words.into(),
        }
    }
    #[test]
    fn fuzzy_matches_subsequences() {
        assert!(fuzzy("xyz", "New note").is_none());
        assert!(fuzzy("nn", "New note").is_some());
        let (_, idx) = fuzzy("nn", "New note").unwrap();
        assert_eq!(idx, vec![0, 4], "prefers word starts");
        let (_, idx) = fuzzy("note", "New note").unwrap();
        assert_eq!(idx, vec![4, 5, 6, 7], "prefers a consecutive run");
        assert_eq!(fuzzy("", "anything").unwrap().0, 0);
        assert!(fuzzy("NOTE", "new note").is_some(), "case-insensitive");
        // Word-start and prefix matches outrank scattered ones.
        let a = fuzzy("sk", "New sketch").unwrap().0;
        let b = fuzzy("sk", "Desk lamp").unwrap().0;
        assert!(a > b, "{a} vs {b}");
        let prefix = fuzzy("zoom", "Zoom in").unwrap().0;
        let inner = fuzzy("zoom", "Fit zoom").unwrap().0;
        assert!(prefix > inner);
    }
    #[test]
    fn rank_orders_and_uses_hidden_words() {
        let list = vec![
            entry("Switch to Night paper", "theme dark"),
            entry("New note", ""),
            entry("New sketch", ""),
            entry("Keyboard shortcuts", "help"),
        ];
        let r = rank(&list, "note");
        assert_eq!(r[0].0, 1);
        assert_eq!(rank(&list, "dark")[0].0, 0, "hidden words match");
        assert!(rank(&list, "dark")[0].2.is_empty(), "but are not highlighted");
        assert_eq!(rank(&list, "new sk")[0].0, 2, "every token must match");
        assert_eq!(rank(&list, "").len(), 4);
        assert!(rank(&list, "qqq").is_empty());
    }

    /// The palette exposes every canvas tool and command, and each one runs.
    #[test]
    fn palette_covers_every_tool_and_command() {
        use crate::tools::*;
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.library.hidden = true;
        let r = rr(0., 0., 1220., 770.);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        let titles: Vec<String> = app.commands().iter().map(|e| e.title.clone()).collect();
        let has = |t: &str| titles.iter().any(|x| x.starts_with(t));
        for want in [
            "Select tool", "Hand tool", "Pen tool", "Eraser tool", "Rectangle tool", "Ellipse tool", "Arrow tool",
            "Text tool", "Link tool", "Shapes", "New note", "New sketch", "Import images", "New agent terminal",
            "Undo", "Redo", "Duplicate selection", "Delete selection", "Select all", "Bring to front", "Send to back",
            "Fit board", "Zoom to selection", "Turn grid snap", "Zoom in", "Zoom out", "Export PNG", "Export .folio",
            "Import .folio", "Rename project", "Find a project", "New project", "New folder", "Move project to trash",
            "Show library", "Move library to the", "Switch to", "Reduce motion", "Bigger interface",
            "Smaller interface", "Reset interface scale", "Keyboard shortcuts", "What's new", "Settings",
            "Frame tool", "New frame", "Frame selection", "Find on canvas", "Go to next frame",
        ] {
            assert!(has(want), "palette is missing {want:?}: {titles:?}");
        }
        // Every entry with a shortcut shows the same keys the board and the help sheet use.
        let sheet: Vec<&str> = crate::help::SHORTCUTS.iter().flat_map(|(_, rows)| rows.iter().map(|(_, k)| *k)).collect();
        for e in app.commands() {
            if !e.key.is_empty() && e.key != "Ctrl+0" && !e.title.contains("Paste") && !e.title.contains("Import images") {
                assert!(
                    sheet.iter().any(|k| k.split(" / ").any(|alt| alt == e.key)),
                    "{} shows {} which the shortcut sheet does not list",
                    e.title,
                    e.key
                );
            }
        }
        // Tools switch through the same App methods as their keys.
        for (title, tool) in [("Rectangle tool", T_RECT), ("Ellipse tool", T_ELLIPSE), ("Arrow tool", T_ARROW), ("Hand tool", HAND), ("Eraser tool", ERASER), ("Text tool", T_TEXT)] {
            let cmd = app.commands().into_iter().find(|e| e.title == title).unwrap().cmd;
            let _ = ctx.run(RawInput::default(), |ctx| app.run_cmd(cmd, ctx, r));
            assert_eq!(app.tool, tool, "{title}");
        }
        // Every other command runs without a native dialog (exports and imports open one).
        let n = app.data.items.len();
        for e in app.commands() {
            if matches!(
                e.cmd,
                Cmd::Paste
                    | Cmd::Dock(Act::Import)
                    | Cmd::OpenProject(_)
                    | Cmd::Library(library::LibCmd::ExportPng | library::LibCmd::ExportBundle | library::LibCmd::Import)
            ) {
                continue;
            }
            app.dialog = None;
            app.ux.settings = false;
            app.ux.help = false;
            let _ = ctx.run(RawInput::default(), |ctx| app.run_cmd(e.cmd, ctx, r));
        }
        assert!(app.data.items.len() >= n, "commands never lose items silently");
        set_theme(LIGHT);
    }
}
