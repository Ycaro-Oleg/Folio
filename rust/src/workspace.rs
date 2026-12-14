//! Windows and WSL targets, project folder bindings and the New terminal picker.
use super::*;
use crate::crew::Role;
use crate::providers::{self, Found};
use std::os::windows::process::CommandExt;
pub const WSL: &str = "C:/Windows/System32/wsl.exe";
/// Installed WSL distributions. Blocking: call from a background thread.
pub fn distribution_list() -> Vec<String> {
    let Ok(out) = std::process::Command::new(WSL)
        .args(["--list", "--quiet"])
        .creation_flags(0x08000000)
        .output()
    else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    let bytes = out.stdout;
    let raw = if bytes.contains(&0) {
        String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    raw.lines()
        .map(|v| v.trim_start_matches('\u{feff}').trim())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}
pub fn split(s: &str) -> Option<(String, String)> {
    let v = s.replace('\\', "/");
    let mut parts = v.strip_prefix("//")?.splitn(3, '/');
    let host = parts.next()?;
    if !host.eq_ignore_ascii_case("wsl.localhost") && !host.eq_ignore_ascii_case("wsl$") {
        return None;
    }
    let distro = parts.next()?;
    if distro.is_empty() {
        return None;
    }
    Some((distro.into(), format!("/{}", parts.next().unwrap_or(""))))
}
pub fn unc(distro: &str, path: &str) -> String {
    format!(r"\\wsl.localhost\{}{}", distro, path.replace('/', r"\"))
}
pub fn linux_home(distro: &str) -> Result<String, String> {
    if let Some(home) = providers::wsl_home(distro) {
        return Ok(home);
    }
    let out = std::process::Command::new(WSL)
        .args(["-d", distro, "--cd", "~", "--exec", "/bin/pwd"])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| e.to_string())?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() && v.starts_with('/') {
        Ok(v)
    } else {
        Err("Could not open this WSL distribution".into())
    }
}
#[derive(Default)]
pub struct Setup {
    pub label: String,
    pub windows: String,
    pub linux: String,
    pub distro: String,
    pub distros: Vec<String>,
    pub wsl: bool,
    pub remember: bool,
    pub tab: usize,
    pub tint: usize,
    pub font: usize,
    pub canvas: bool,
    pub shell: String,
    pub monitor: bool,
    pub settings: bool,
    /// Role for a new agent. `Custom` takes its name from `custom`.
    pub role: Option<Role>,
    pub custom: String,
    role_touched: bool,
    probed: bool,
}
impl Setup {
    fn new(folder: &str, settings: bool) -> Self {
        let distros = providers::distros().unwrap_or_default();
        let target = split(folder);
        let mut res = Setup {
            windows: folder.to_string(),
            linux: "~".into(),
            distro: distros.first().cloned().unwrap_or_default(),
            distros,
            settings,
            remember: true,
            monitor: true,
            role: Role::suggested(0),
            ..Default::default()
        };
        if let Some((d, p)) = target {
            res.distro = d;
            res.linux = p;
            res.wsl = true;
            res.windows = String::new();
        }
        res
    }
    /// The role to store for the new agent.
    pub fn chosen_role(&self) -> Option<Role> {
        match &self.role {
            Some(Role::Custom(_)) => Some(Role::Custom(self.custom.trim().chars().take(24).collect())),
            r => r.clone(),
        }
    }
    pub fn path(&self) -> Result<String, String> {
        if self.wsl {
            if self.distro.is_empty() {
                return Err("No WSL distribution installed".into());
            }
            let mut path = self.linux.trim().to_string();
            if let Some((d, p)) = split(&path) {
                if d != self.distro {
                    return Err("Choose the matching distribution".into());
                }
                path = p;
            }
            if path == "~" || path.starts_with("~/") {
                path = linux_home(&self.distro)? + &path[1..];
            }
            if !path.starts_with('/') || path.contains('\\') || path.split('/').any(|s| s == "..") {
                return Err("Use an absolute Linux path, such as /home/user/project".into());
            }
            Ok(unc(&self.distro, &path))
        } else {
            let win = self.windows.trim();
            if split(win).is_some() {
                return Err("Select WSL to work in this Linux folder".into());
            }
            if !Path::new(win).is_absolute() {
                return Err("Choose a Windows folder".into());
            }
            Ok(win.to_string())
        }
    }
    fn browse(&mut self) -> Result<(), String> {
        let mut start = self.path().unwrap_or_default();
        if self.wsl && !Path::new(&start).is_dir() {
            start = unc(&self.distro, &linux_home(&self.distro)?);
        }
        let mut dlg = rfd::FileDialog::new().set_title("Choose the project root");
        if Path::new(&start).is_dir() {
            dlg = dlg.set_directory(&start);
        }
        if let Some(p) = dlg.pick_folder() {
            let full = p.to_string_lossy().to_string();
            if let Some((d, path)) = split(&full) {
                self.wsl = true;
                self.distro = d;
                self.linux = path;
            } else if self.wsl {
                let normalized = full.replace('\\', "/");
                if normalized.as_bytes().get(1) == Some(&b':') {
                    self.linux = format!(
                        "/mnt/{}{}",
                        normalized[..1].to_lowercase(),
                        &normalized[2..]
                    );
                } else {
                    return Err("Select a Linux folder or a mounted drive".into());
                }
            } else {
                self.windows = full
            }
        }
        Ok(())
    }
    /// Provider readiness on the selected target.
    fn readiness(&self, ctx: &Context) -> [Found; 4] {
        if self.wsl {
            providers::wsl(&self.distro, ctx)
        } else {
            [0, 1, 2, 3].map(providers::windows)
        }
    }
}
pub fn apply_binding(data: &mut Book, file: &Path) -> Result<bool, String> {
    if !file.exists() {
        return Ok(false);
    }
    #[derive(Deserialize)]
    struct Binding {
        project: String,
        group: String,
        previous: String,
        target: String,
    }
    let v: Binding = serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut changed = false;
    let mut apply = |group: &str, name: &str, folder: &mut String| {
        if group == v.group && name == v.project && folder == &v.previous {
            *folder = v.target.clone();
            changed = true;
        }
    };
    apply(&data.library.group, &data.library.project, &mut data.folder);
    for p in &mut data.library.others {
        apply(&p.group, &p.project, &mut p.folder)
    }
    Ok(changed)
}
/// The crew template's position among the quick-start tiles (after the four providers).
pub const CREW: usize = 4;
/// A tab, segment or plain text button in the picker, following the active theme.
fn action(ui: &mut Ui, r: Rect, s: &str, ic: &str, on: bool) -> bool {
    let th = t();
    let h = ui
        .interact(r, ui.id().with((s, r.left() as i32, r.top() as i32)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    ux::stop(ui, &h);
    let hover = motion::fade(ui.ctx(), h.id.with("over"), h.hovered(), 0.1);
    let down = motion::fade(ui.ctx(), h.id.with("down"), h.is_pointer_button_down_on(), 0.07);
    let p = ui.painter();
    let b = r.shrink(1.5 * down);
    if on {
        p.add(shadow(0).as_shape(b, 8));
        p.rect(b, 8, th.raised, Stroke::new(1.0_f32, th.line_soft), StrokeKind::Inside);
    } else if hover > 0. {
        p.rect_filled(b, 8, fade(th.tint_hover, hover));
    }
    if h.has_focus() {
        focus_ring(p, b, 8, th.accent);
    }
    let c = if on { th.ink } else { mix(th.muted, th.ink, hover) };
    if !ic.is_empty() {
        icon(p, b.center() - vec2(0., 10.), ic, 22., if on { th.accent } else { c })
    }
    p.text(
        b.center() + vec2(0., if ic.is_empty() { 0. } else { 14. }),
        Align2::CENTER_CENTER,
        s,
        font(if ic.is_empty() { 14. } else { 13. }, on),
        c,
    );
    h.clicked()
}
/// Readiness label and color for a provider on the selected target.
fn readiness(found: &Found) -> (&'static str, Color32) {
    let th = t();
    match found {
        Found::Ready(_) => ("Ready", th.success),
        Found::Checking => ("Checking…", th.muted),
        Found::Missing => ("Not installed", th.warning),
        Found::Failed(_) => ("Unavailable", th.warning),
    }
}
/// A quick-start tile: icon, name and a status line (a provider's readiness, or the size
/// of the crew template).
#[allow(clippy::too_many_arguments)]
fn tile(ui: &mut Ui, r: Rect, salt: usize, glyph: &str, name: &str, on: bool, dim: bool, status: (&str, Color32), tip: String) -> bool {
    let th = t();
    let h = ui
        .interact(r, ui.id().with(("provider", salt)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    ux::stop(ui, &h);
    let hover = motion::fade(ui.ctx(), h.id.with("over"), h.hovered(), 0.1);
    let sel = motion::fade(ui.ctx(), h.id.with("sel"), on, 0.14);
    let down = motion::fade(ui.ctx(), h.id.with("down"), h.is_pointer_button_down_on(), 0.07);
    let p = ui.painter();
    let b = r.shrink(1.5 * down);
    p.rect(
        b,
        10,
        mix(fade(th.tint_hover, hover), th.accent_soft, sel),
        Stroke::new(1.0_f32, mix(th.line_soft, th.accent, sel * 0.7)),
        StrokeKind::Inside,
    );
    if h.has_focus() {
        focus_ring(p, b, 10, th.accent);
    }
    let c = if dim {
        th.faint
    } else {
        mix(mix(th.muted, th.ink, hover), th.ink, sel)
    };
    icon(p, b.center() - vec2(0., 14.), glyph, 19., if on && !dim { th.accent } else { c });
    p.text(b.center() + vec2(0., 5.), Align2::CENTER_CENTER, name, font(13., on), c);
    let (label, col) = status;
    let g = p.layout_no_wrap(label.into(), FontId::proportional(11.), col);
    let w = g.size().x + 10.;
    let at = pos2(b.center().x - w / 2., b.center().y + 21.);
    p.circle_filled(at + vec2(2.5, 0.), 2.5, col);
    p.galley(at + vec2(10., -g.size().y / 2.), g, col);
    let clicked = h.clicked();
    h.on_hover_text(tip);
    clicked
}
/// A quick-start provider tile with its readiness on the selected target.
fn provider_tile(ui: &mut Ui, r: Rect, k: usize, on: bool, found: &Found, wsl: bool) -> bool {
    let names = ["Claude Code", "Codex", "Gemini", "Shell"];
    let missing = matches!(found, Found::Missing | Found::Failed(_));
    let tip = match found {
        Found::Ready(l) => format!("Ready · {} ({})", l.exe.display(), l.via),
        Found::Checking => "Looking for this CLI…".into(),
        Found::Missing => format!("Not installed · {}", providers::hint(k, wsl)),
        Found::Failed(e) => e.clone(),
    };
    tile(ui, r, k, crew::PROVIDER_ICON[k], names[k], on, missing, readiness(found), tip)
}
fn edit(ui: &mut Ui, r: Rect, val: &mut String, hint: &str) {
    crate::dialogs::field(ui, r, val, hint);
}
fn toggle(ui: &mut Ui, r: Rect, label: &str, value: &mut bool) {
    let th = t();
    if switch(ui, r, *value, label) {
        *value = !*value;
    }
    text(ui.painter(), r.left_center(), label, 14., th.ink, true);
}
/// Role chips: four presets and a custom name. Choosing Custom folds the presets to icons.
fn role_row(ui: &mut Ui, r: Rect, m: &mut Setup) {
    let th = t();
    let custom = matches!(m.role, Some(Role::Custom(_)));
    let a = motion::linear(ui.ctx(), Id::new("role-custom"), custom, 0.16);
    let gap = 4.;
    let label_w = |s: &str| measure(ui.ctx(), s, 13., false) + 41.;
    // Chips share the spare width evenly on top of their own label width.
    let natural: Vec<f32> = Role::PRESETS.iter().map(|r| label_w(r.name())).collect();
    let spare = ((r.width() - 4. * gap - natural.iter().sum::<f32>() - label_w("Custom")) / 5.).max(0.);
    let folded = 40.;
    let mut x = r.left();
    for (i, role) in Role::PRESETS.into_iter().enumerate() {
        let open = natural[i] + spare;
        let preset = open + (folded - open) * a;
        let cell = Rect::from_min_size(pos2(x, r.top()), vec2(preset, r.height()));
        x += preset + gap;
        let on = m.role.as_ref() == Some(&role);
        let h = ui
            .interact(cell, Id::new(("role-chip", role.name())), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        ux::stop(ui, &h);
        let hover = motion::fade(ui.ctx(), h.id.with("over"), h.hovered(), 0.1);
        let p = ui.painter();
        let b = cell.shrink(if h.is_pointer_button_down_on() { 1.5 } else { 0. });
        let tint = role.color();
        p.rect(
            b,
            8,
            if on { fade(tint, 0.14) } else { mix(th.sunken, th.hover, hover) },
            (1., if on { fade(tint, 0.7) } else { th.line_soft }),
            StrokeKind::Inside,
        );
        if h.has_focus() {
            focus_ring(p, b, 8, th.accent);
        }
        let col = if on { tint } else { mix(th.muted, th.ink, hover) };
        if preset < natural[i] - 4. {
            icon(p, b.center(), role.icon(), 15., col);
        } else {
            icon(p, b.left_center() + vec2(16., 0.), role.icon(), 14., col);
            text(p, b.left_center() + vec2(29., 0.), role.name(), 13., if on { th.ink } else { col }, on);
        }
        if h.clicked() {
            m.role = if on { None } else { Some(role.clone()) };
            m.role_touched = true;
        }
        h.on_hover_text(role.name());
    }
    let cell = Rect::from_min_max(pos2(x, r.top()), r.right_bottom());
    let p = ui.painter().clone();
    if custom {
        let tint = Role::Custom(String::new()).color();
        p.rect(cell, 8, fade(tint, 0.12), (1., fade(tint, 0.7)), StrokeKind::Inside);
        icon(&p, cell.left_center() + vec2(16., 0.), "user-cog", 14., tint);
        let field = ui.put(
            Rect::from_min_max(cell.left_top() + vec2(30., 5.), cell.right_bottom() - vec2(30., 5.)),
            TextEdit::singleline(&mut m.custom)
                .frame(false)
                .char_limit(24)
                .hint_text(RichText::new("Name this role").color(th.faint))
                .text_color(th.ink)
                .font(FontId::proportional(14.)),
        );
        ux::text_stop(ui, &field);
        if field.has_focus() {
            focus_ring(&p, cell, 8, th.accent);
        }
        let clear = Rect::from_center_size(cell.right_center() - vec2(16., 0.), vec2(24., 24.));
        if Btn::icon("x").sizes(13., 13.).radius(6).tip("No role").id("role-custom-clear").show(ui, clear).clicked() {
            m.role = None;
            m.role_touched = true;
        }
    } else {
        let h = ui
            .interact(cell, Id::new("role-chip-custom"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        ux::stop(ui, &h);
        let hover = motion::fade(ui.ctx(), h.id.with("over"), h.hovered(), 0.1);
        p.rect(cell, 8, mix(th.sunken, th.hover, hover), (1., th.line_soft), StrokeKind::Inside);
        if h.has_focus() {
            focus_ring(&p, cell, 8, th.accent);
        }
        let col = mix(th.muted, th.ink, hover);
        icon(&p, cell.left_center() + vec2(16., 0.), "user-cog", 14., col);
        text(&p, cell.left_center() + vec2(29., 0.), "Custom", 13., col, false);
        if h.clicked() {
            m.role = Some(Role::Custom(String::new()));
            m.role_touched = true;
        }
    }
}
/// Install guidance for a missing provider, with a copy button for the command.
fn install_hint(ui: &mut Ui, r: Rect, k: usize, wsl: bool, found: &Found) -> bool {
    let th = t();
    let p = ui.painter().clone();
    p.rect(r, 8, th.warning_soft, (1., fade(th.warning, 0.45)), StrokeKind::Inside);
    let cmd = match found {
        Found::Failed(e) => e.clone(),
        _ => providers::hint(k, wsl).to_string(),
    };
    icon(&p, r.left_center() + vec2(16., 0.), "download", 15., th.warning);
    p.text(
        r.left_center() + vec2(32., 0.),
        Align2::LEFT_CENTER,
        library::short(&cmd, 46),
        FontId::monospace(13.),
        th.ink,
    );
    if matches!(found, Found::Failed(_)) {
        return false;
    }
    let b = Rect::from_min_size(r.right_top() + vec2(-74., 4.), vec2(70., r.height() - 8.));
    let copied = Btn::new("copy", "Copy").tone(Tone::Soft).sizes(13., 13.).radius(7).tip("Copy the install command").show(ui, b).clicked();
    if copied {
        ui.ctx().copy_text(cmd);
    }
    copied
}
/// The crew template as rows: each role with the provider that fills it and its readiness.
fn crew_rows(ui: &mut Ui, r: Rect, members: &[crew::Member], ready: &[Found; 4]) {
    let th = t();
    let p = ui.painter().clone();
    p.rect(r, 10, th.sunken, (1., th.line_soft), StrokeKind::Inside);
    let row_h = r.height() / members.len().max(1) as f32;
    for (i, m) in members.iter().enumerate() {
        let row = Rect::from_min_size(r.min + vec2(0., i as f32 * row_h), vec2(r.width(), row_h));
        if i > 0 {
            p.line_segment([row.left_top() + vec2(12., 0.), row.right_top() - vec2(12., 0.)], (1., th.line_soft));
        }
        let y = row.center().y;
        let skip = m.skip.is_some();
        let tint = if skip { th.faint } else { m.role.color() };
        p.circle_filled(pos2(row.left() + 22., y), 12., fade(tint, 0.16));
        icon(&p, pos2(row.left() + 22., y), m.role.icon(), 13., tint);
        text(&p, pos2(row.left() + 42., y), m.role.name(), 13.5, if skip { th.faint } else { th.ink }, true);
        if i + 1 < members.len() {
            icon(&p, pos2(row.left() + 132., y), "arrow-right", 12., th.faint);
        }
        crew::provider_tile(&p, pos2(row.left() + 166., y), 20., m.kind);
        text(&p, pos2(row.left() + 182., y), providers::LABELS[m.kind], 13., if skip { th.faint } else { th.ink }, false);
        let (label, col) = if skip { ("Skipped · not installed", th.warning) } else { readiness(&ready[m.kind]) };
        let w = measure(ui.ctx(), label, 11.5, false);
        p.circle_filled(pos2(row.right() - 18. - w - 8., y), 2.5, col);
        p.text(pos2(row.right() - 14., y), Align2::RIGHT_CENTER, label, FontId::proportional(11.5), col);
        let tip = match (&m.skip, m.role.clone()) {
            (Some(why), _) => format!("{why} · the crew starts without this role"),
            (None, Role::Reviewer) if m.kind == 2 => "Reviews on Gemini: a second model checks the work".into(),
            (None, Role::Reviewer) => "Reviews on Claude Code (install Gemini to review with a second model)".into(),
            (None, role) => format!("{} on {}", role.name(), providers::LABELS[m.kind]),
        };
        ui.interact(row, Id::new(("crew-row", i)), Sense::hover()).on_hover_text(tip);
    }
}
/// Terminal pane accents on Paper, for exports and the minimap. Prefer [`tint`].
pub const TINT: [Color32; 5] = theme::AGENTS_LIGHT.pane;
/// Accent color of a terminal pane in the active theme. The first is the theme accent.
pub fn tint(i: usize) -> Color32 {
    t().agents.pane[i.min(4)]
}
impl App {
    pub fn open_setup(&mut self, settings: bool) {
        self.reset();
        self.setup = Setup::new(&self.data.folder, settings);
        self.chosen = 0;
        self.dialog = Some(Dialog::Add);
    }
    fn confirm_setup(&mut self, ctx: &Context) -> Result<(), String> {
        let folder = self.setup.path()?;
        if !Path::new(&folder).is_dir() {
            return Err("Folder unavailable. Browse to an existing project root.".into());
        }
        if self.setup.settings {
            self.data.folder = folder;
            self.dirty = true;
            self.dialog = None;
            self.notice = "Project folder saved for future terminals".into();
            return Ok(());
        }
        if self.chosen == CREW {
            let ready = self.setup.readiness(ctx);
            let look = crew::CrewLook { canvas: self.setup.canvas, monitor: self.setup.monitor, font: self.setup.font };
            self.spawn_crew(ctx, folder.clone(), &ready, look)?;
        } else {
            let role = self.setup.chosen_role();
            self.add(self.chosen, ctx)?;
            if self.chosen < 3 {
                if let Some(id) = self.data.items.last().filter(|o| o.kind < 3).map(|o| o.id) {
                    self.crew.set_role(id, role);
                }
            }
        }
        if self.setup.remember {
            self.data.folder = folder;
        }
        Ok(())
    }
    pub fn setup_modal(&mut self, ctx: &Context, r: Rect) {
        let th = t();
        let size = vec2(500., if self.setup.settings { 332. } else { 552. });
        let at = r.center() - size / 2.;
        ctx.layer_painter(LayerId::new(Order::Middle, Id::new("shade")))
            .rect_filled(r, 0, th.veil);
        if !self.setup.probed {
            self.setup.probed = true;
            providers::refresh(ctx);
        }
        if self.setup.distros.is_empty() {
            if let Some(list) = providers::distros() {
                if self.setup.distro.is_empty() {
                    self.setup.distro = list.first().cloned().unwrap_or_default();
                }
                self.setup.distros = list;
            }
        }
        let ready = self.setup.readiness(ctx);
        let members = crew::plan(&ready);
        Area::new(Id::new("new-terminal"))
            .order(Order::Foreground)
            .movable(false)
            .fixed_pos(at)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let root = ui.min_rect().min;
                let f = |x, y, w, h| Rect::from_min_size(root + vec2(x, y), vec2(w, h));
                let at = |x, y| root + vec2(x, y);
                let p = ui.painter().clone();
                elevated(&p, f(0., 0., size.x, size.y), 17, th.raised, th.line_soft, 3);
                p.line_segment([at(0., 49.), at(500., 49.)], (1., th.line_soft));
                let settings = self.setup.settings;
                let cancel = Btn::new("", "Cancel").sizes(14., 14.).radius(9).tip("Close without creating").key("Esc").id("setup-cancel");
                if cancel.show(ui, f(9., 6., 74., 36.)).clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                    self.dialog = None;
                    self.reset();
                    return;
                }
                let crew_pick = !settings && self.chosen == CREW;
                p.text(
                    at(250., 24.),
                    Align2::CENTER_CENTER,
                    if settings {
                        "Project folder"
                    } else if crew_pick {
                        "New crew"
                    } else {
                        "New terminal"
                    },
                    font(17., true),
                    th.ink,
                );
                let chosen = self.chosen.min(3);
                let blocked = !settings
                    && if crew_pick {
                        members.iter().all(|m| m.skip.is_some())
                    } else {
                        matches!(ready[chosen], Found::Missing | Found::Failed(_))
                    };
                let go = Btn::new("", if settings { "Save" } else { "Create" })
                    .tone(Tone::Primary)
                    .sizes(15., 15.)
                    .radius(9)
                    .enabled(!blocked)
                    .tip(if crew_pick { "Open the crew on the board" } else { "Open the terminal on the board" })
                    .key("Enter")
                    .id("create")
                    .show(ui, f(413., 6., 77., 36.));
                let go = if blocked {
                    go.on_hover_text(if crew_pick {
                        "Install Claude Code, Codex or Gemini first".to_string()
                    } else {
                        format!("Install {} first", providers::LABELS[chosen])
                    })
                } else {
                    go
                };
                let m = &mut self.setup;
                if !settings {
                    text(&p, at(19., 69.), "QUICK START", 11., th.muted, true);
                    let target = if m.wsl {
                        format!("WSL · {}", if m.distro.is_empty() { "…" } else { &m.distro })
                    } else {
                        "Windows".into()
                    };
                    p.text(at(481., 69.), Align2::RIGHT_CENTER, format!("Readiness on {target}"), FontId::proportional(11.), th.muted);
                    for (k, found) in ready.iter().enumerate() {
                        if provider_tile(ui, f(16. + 94. * k as f32, 84., 90., 61.), k, self.chosen == k, found, m.wsl) {
                            self.chosen = k;
                            if !m.role_touched {
                                m.role = Role::suggested(k);
                            }
                            self.notice.clear();
                        }
                    }
                    let n = members.iter().filter(|m| m.skip.is_none()).count();
                    let status = match n {
                        0 => ("Unavailable", th.warning),
                        3 => ("3 agents", th.success),
                        2 => ("2 agents", th.warning),
                        _ => ("1 agent", th.warning),
                    };
                    let tip = "Planner, Builder and Reviewer linked left to right, with a shared brief note".to_string();
                    if tile(ui, f(16. + 94. * 4., 84., 90., 61.), CREW, "users", "Crew", self.chosen == CREW, n == 0, status, tip) {
                        self.chosen = CREW;
                        self.notice.clear();
                    }
                    p.rect(f(17., 157., 466., 35.), 9, th.sunken, (1., th.line_soft), StrokeKind::Inside);
                    for (i, name) in ["Details", "Appearance", "Agent"].iter().enumerate() {
                        if action(ui, f(19. + 154. * i as f32, 159., 154., 31.), name, "", m.tab == i) {
                            m.tab = i;
                            self.notice.clear();
                        }
                    }
                }
                let chosen = self.chosen.min(CREW);
                let names = ["Claude Code", "Codex", "Gemini", "Shell", "Crew"];
                if settings || m.tab == 0 {
                    let y = if settings { 114. } else { 335. };
                    if settings {
                        text(&p, at(20., 75.), &short(&self.data.library.project, 42), 16., th.ink, true);
                        text(
                            &p,
                            at(20., 95.),
                            "New terminals inherit this folder. Active sessions stay where they are.",
                            13.,
                            th.muted,
                            false,
                        );
                    } else if chosen == CREW {
                        text(&p, at(20., 215.), "Crew", 13., th.muted, true);
                        p.text(
                            at(481., 215.),
                            Align2::RIGHT_CENTER,
                            "Linked left to right · shared brief note",
                            FontId::proportional(11.),
                            th.muted,
                        );
                        crew_rows(ui, f(19., 229., 462., 104.), &members, &ready);
                    } else {
                        text(&p, at(20., 215.), "Terminal name", 13., th.muted, true);
                        edit(ui, f(19., 231., 462., 36.), &mut m.label, names[chosen]);
                        if chosen == 3 {
                            text(&p, at(20., 285.), "Command", 13., th.muted, true);
                            edit(
                                ui,
                                f(19., 299., 462., 34.),
                                &mut m.shell,
                                if m.wsl {
                                    "bash · optional startup command"
                                } else {
                                    "PowerShell · optional startup command"
                                },
                            );
                        } else if blocked {
                            let what = if matches!(ready[chosen], Found::Failed(_)) {
                                format!("{} is unavailable", names[chosen])
                            } else {
                                format!("{} is not installed on {}", names[chosen], if m.wsl { "this distribution" } else { "Windows" })
                            };
                            text(&p, at(20., 285.), &what, 13., th.warning, true);
                            if install_hint(ui, f(19., 299., 462., 34.), chosen, m.wsl, &ready[chosen]) {
                                self.notice = "Install command copied · reopen this picker after installing".into();
                            }
                        } else {
                            text(&p, at(20., 285.), "Role", 13., th.muted, true);
                            p.text(
                                at(481., 285.),
                                Align2::RIGHT_CENTER,
                                "Shown on the pane · change it any time",
                                FontId::proportional(11.),
                                th.muted,
                            );
                            role_row(ui, f(19., 299., 462., 34.), m);
                        }
                    }
                    text(&p, at(20., y + 25.), "Run in", 14., th.ink, true);
                    if let Some(i) = segmented(ui, f(221., y + 9., 260., 33.), &[("", "Windows"), ("", "WSL")], m.wsl as usize, "setup-target") {
                        m.wsl = i == 1;
                        self.notice.clear();
                    }
                    if m.wsl {
                        text(&p, at(20., y + 61.), "Distribution", 13., th.muted, false);
                        let loading = providers::distros().is_none();
                        ui.scope_builder(UiBuilder::new().max_rect(f(221., y + 46., 260., 32.)), |ui| {
                            ui.spacing_mut().interact_size.y = 29.;
                            let combo = ComboBox::from_id_salt("distro")
                                .width(260.)
                                .selected_text(if !m.distro.is_empty() {
                                    m.distro.as_str()
                                } else if loading {
                                    "Looking for distributions…"
                                } else {
                                    "No distributions found"
                                })
                                .show_ui(ui, |ui| {
                                    for d in &m.distros {
                                        if ui.selectable_value(&mut m.distro, d.clone(), d).changed() {
                                            m.linux = "~".into();
                                        }
                                    }
                                });
                            ux::stop(ui, &combo.response);
                            if combo.response.has_focus() {
                                focus_ring(ui.painter(), combo.response.rect, 8, th.accent);
                            }
                        });
                    } else {
                        text(&p, at(20., y + 61.), "Local Windows process", 13., th.muted, false);
                    }
                    text(&p, at(20., y + 91.), "Working directory", 13., th.muted, true);
                    edit(
                        ui,
                        f(19., y + 105., 361., 36.),
                        if m.wsl { &mut m.linux } else { &mut m.windows },
                        if m.wsl { "/home/user/project" } else { "Choose a folder" },
                    );
                    let browse = Btn::new("folder-open", "Browse…").tone(Tone::Soft).sizes(15., 13.5).radius(10).tip("Pick the project root");
                    if browse.show(ui, f(386., y + 105., 95., 36.)).clicked() {
                        self.notice = m.browse().err().unwrap_or_default();
                    }
                    if !settings {
                        toggle(ui, f(20., y + 149., 460., 27.), "Use as project default", &mut m.remember);
                    } else {
                        text(
                            &p,
                            at(20., y + 167.),
                            "Choose the repository root containing your code and project instructions.",
                            13.,
                            th.muted,
                            false,
                        );
                    }
                } else if m.tab == 1 {
                    if chosen == CREW {
                        text(&p, at(20., 226.), "Terminal accents", 15., th.ink, true);
                        text(&p, at(20., 250.), "Each role gets its own accent: Planner blue, Builder green, Reviewer purple.", 13., th.muted, false);
                        for (i, c) in [1usize, 0, 2].iter().enumerate() {
                            p.circle_filled(at(34. + 40. * i as f32, 286.), 13., tint(*c));
                        }
                    } else {
                        text(&p, at(20., 226.), "Terminal accent", 15., th.ink, true);
                        for i in 0..5 {
                            let q = f(17. + 54. * i as f32, 250., 46., 46.);
                            p.circle_filled(q.center(), 17., tint(i));
                            let h = ui
                                .interact(q, Id::new(("tint", i)), Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(["Theme accent", "Blue", "Purple", "Clay", "Graphite"][i]);
                            ux::stop(ui, &h);
                            let ring = motion::fade(ui.ctx(), h.id.with("over"), h.hovered() || h.has_focus(), 0.1);
                            if ring > 0. {
                                p.circle_stroke(q.center(), 20., (1.5, fade(if h.has_focus() { th.accent } else { th.muted }, ring)));
                            }
                            if h.clicked() {
                                m.tint = i;
                            }
                            if m.tint == i {
                                icon(&p, q.center(), "check", 18., th.raised);
                            }
                        }
                    }
                    text(&p, at(20., 327.), "Terminal text", 15., th.ink, true);
                    for (i, s) in ["Regular", "Large", "Extra large"].iter().enumerate() {
                        if action(ui, f(19. + 155. * i as f32, 346., 151., 36.), s, "", m.font == i) {
                            m.font = i;
                        }
                    }
                    // Preview: the terminal screen stays dark in both themes.
                    let preview = f(19., 404., 462., 89.);
                    p.rect_filled(preview, 12, th.terminal);
                    let accent = if chosen == CREW { tint(1) } else { tint(m.tint) };
                    p.rect_filled(f(19., 404., 5., 89.), 2, accent);
                    p.text(
                        at(43., 447.),
                        Align2::LEFT_CENTER,
                        format!("$ {}", if chosen == CREW { "claude" } else { names[chosen] }),
                        FontId::monospace(13. + 2. * m.font as f32),
                        terminal::FG,
                    );
                } else {
                    toggle(ui, f(20., 215., 458., 38.), "Live status", &mut m.monitor);
                    text(
                        &p,
                        at(20., 265.),
                        "The status chip in the title bar animates while the session works.",
                        13.,
                        th.muted,
                        false,
                    );
                    if chosen < 3 || chosen == CREW {
                        toggle(ui, f(20., 308., 458., 38.), "Canvas access", &mut m.canvas);
                        let who = if chosen == CREW { "these agents" } else { "this agent" };
                        text(&p, at(20., 365.), &format!("Allow {who} to read and edit the active project board."), 13., th.muted, false);
                        text(&p, at(20., 388.), "Each request applies as one edit you can undo or review.", 13., th.muted, false);
                        text(&p, at(20., 411.), "Toggle access later using the panel icon on the terminal.", 13., th.muted, false);
                        text(&p, at(20., 446.), "Linked agents can message each other; you approve every message.", 13., th.ink, false);
                    } else {
                        text(&p, at(20., 320.), "Shell sessions accept input directly in the terminal.", 14., th.ink, false);
                    }
                }
                if !self.notice.is_empty() {
                    text(&p, at(20., size.y - 20.), &short(&self.notice, 66), 13., th.danger, false);
                }
                let enter = ctx.input(|i| i.key_pressed(Key::Enter)) && !ctx.wants_keyboard_input();
                if (go.clicked() || enter) && !blocked {
                    if let Err(e) = self.confirm_setup(ctx) {
                        self.notice = e;
                    }
                    ctx.request_repaint();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crew_tile_switches_the_picker_to_the_template() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.open_setup(false);
        let r = rr(0., 0., 1220., 770.);
        let click = |app: &mut App, pos: Pos2| {
            for _ in 0..2 {
                crate::test_frame(&ctx, app, r, vec![]);
            }
            for pressed in [true, false] {
                let button = Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() };
                crate::test_frame(&ctx, app, r, vec![Event::PointerMoved(pos), button]);
            }
        };
        // The modal is 500 wide and centered: tiles start at x 376, 94 apart, at y 193..254.
        click(&mut app, pos2(797., 224.));
        assert_eq!(app.chosen, CREW);
        assert_eq!(app.dialog, Some(Dialog::Add));
        click(&mut app, pos2(421., 224.));
        assert_eq!(app.chosen, 0);
        // The template follows readiness: with no CLI installed every role is skipped.
        let missing = [Found::Missing, Found::Missing, Found::Missing, Found::Missing];
        assert!(crew::plan(&missing).iter().all(|m| m.skip.is_some()));
        // The keyboard walks the picker with Folio's focus ring: Tab stays inside the dialog
        // and reaches the buttons, the quick-start tiles, the tabs and the fields; Enter on
        // the Crew tile picks it.
        let key = |k: Key, m: Modifiers| Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m };
        let mut seen = vec![];
        let mut crew_tile = None;
        for _ in 0..40 {
            crate::test_frame(&ctx, &mut app, r, vec![key(Key::Tab, Modifiers::NONE)]);
            let s = app.ux.focus_stop.expect("Tab lands on a picker control");
            assert_eq!(s.zone, crate::ux::Zone::Dialog);
            if s.rect.center().distance(pos2(797., 224.)) < 20. {
                crew_tile = Some(s.id);
            }
            if !seen.contains(&s.id) {
                seen.push(s.id);
            }
        }
        assert!(seen.len() >= 12, "only {} stops", seen.len());
        let tile = crew_tile.expect("Tab reaches the Crew tile");
        ctx.memory_mut(|m| m.request_focus(tile));
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Enter, Modifiers::NONE)]);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        assert_eq!(app.chosen, CREW);
    }
    #[test]
    fn targets_roundtrip() {
        let unc_path = unc("Ubuntu-24.04", "/home/dev/Project Files");
        let (d, p) = split(&unc_path).unwrap();
        assert_eq!(d, "Ubuntu-24.04");
        assert_eq!(p, "/home/dev/Project Files");
        assert_eq!(split(r"\\wsl$\Ubuntu\home\dev").unwrap().1, "/home/dev");
        assert!(split("U:/source/project").is_none());
        let mut m = Setup {
            distro: d,
            linux: p,
            wsl: true,
            windows: "U:/Windows Project".into(),
            ..Default::default()
        };
        assert_eq!(m.path().unwrap(), unc_path);
        m.wsl = false;
        assert_eq!(m.path().unwrap(), "U:/Windows Project");
        m.wsl = true;
        m.linux = "../other".into();
        assert!(m.path().is_err());
        m.role = Some(Role::Custom(String::new()));
        m.custom = "  Release captain  ".into();
        assert_eq!(m.chosen_role(), Some(Role::Custom("Release captain".into())));
    }
    #[test]
    fn project_default_survives_switch_and_restart() {
        let mut b = Book::default();
        b.init();
        let target = unc("Ubuntu", "/home/user/app");
        let temp = std::env::temp_dir().join(format!("binding-{}.json", std::process::id()));
        fs::write(&temp,serde_json::to_vec(&serde_json::json!({"project":b.library.project,"group":b.library.group,"previous":b.folder,"target":target})).unwrap()).unwrap();
        b.library.others.push(library::Page::default());
        b.switch(0);
        assert!(apply_binding(&mut b, &temp).unwrap());
        assert_ne!(b.folder, target);
        let mut restored: Book = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        restored.switch(0);
        assert_eq!(restored.folder, target);
        restored.folder = "U:/changed".into();
        assert!(!apply_binding(&mut restored, &temp).unwrap());
        fs::remove_file(temp).unwrap();
    }
}
