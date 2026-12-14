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
        add(Cmd::Paste, "Paste screenshot".into(), "Create", "clipboard", "Ctrl+V", "image clipboard");
        for (a, title, icon, key, words) in self.arrange_commands() {
            add(Cmd::Arrange(a), title, "Arrange", icon, key, words);
        }
        add(Cmd::ZoomIn, "Zoom in".into(), "View", "zoom-in", "", "bigger magnify");
        add(Cmd::ZoomOut, "Zoom out".into(), "View", "zoom-out", "", "smaller");
        add(Cmd::ZoomReset, "Zoom to 100%".into(), "View", "scan-search", "", "actual size reset");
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
        add(Cmd::Help, "Keyboard shortcuts".into(), "Help", "keyboard", "?", "help keys hotkeys cheatsheet");
        add(Cmd::Settings, "Settings".into(), "Folio", "settings", "", "preferences options");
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
            // Keyboard navigation happens before the text field sees the keys.
            let (up, down, enter, page_up, page_down) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp)
                        | i.consume_key(Modifiers::SHIFT, Key::Tab),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown)
                        | i.consume_key(Modifiers::NONE, Key::Tab),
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
                                label(&clip, rr.right_center() - vec2(14., 0.), Align2::RIGHT_CENTER, e.group, 12., th.faint, false);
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
                        th.faint,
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
}
