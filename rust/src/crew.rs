//! Agents as teammates on the board: roles, provider identity, status chips, the terminal
//! pane header, session lifecycle (restart and graceful quit) and the `agents` capture.
//!
//! Roles and the handoff history persist in `data/crew.json`, keyed by the globally unique
//! item id, so `library.json` and the shared `Item` schema stay untouched.
use super::*;
use crate::flow::{self, Handoff};
use crate::terminal::Status;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What an agent is for. Chosen in the picker and editable from the pane header.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub enum Role {
    Planner,
    Builder,
    Reviewer,
    Researcher,
    Custom(String),
}
impl Role {
    pub const PRESETS: [Role; 4] = [Role::Planner, Role::Builder, Role::Reviewer, Role::Researcher];
    pub fn name(&self) -> &str {
        match self {
            Role::Planner => "Planner",
            Role::Builder => "Builder",
            Role::Reviewer => "Reviewer",
            Role::Researcher => "Researcher",
            Role::Custom(s) if s.trim().is_empty() => "Custom",
            Role::Custom(s) => s.trim(),
        }
    }
    pub fn icon(&self) -> &'static str {
        match self {
            Role::Planner => "route",
            Role::Builder => "hammer",
            Role::Reviewer => "scan-eye",
            Role::Researcher => "telescope",
            Role::Custom(_) => "user-cog",
        }
    }
    pub fn color(&self) -> Color32 {
        match self {
            Role::Planner => Color32::from_rgb(64, 92, 170),
            Role::Builder => Color32::from_rgb(29, 104, 74),
            Role::Reviewer => Color32::from_rgb(132, 66, 140),
            Role::Researcher => Color32::from_rgb(150, 98, 18),
            Role::Custom(_) => Color32::from_rgb(82, 90, 96),
        }
    }
    /// The starting role the picker suggests for a provider.
    pub fn suggested(kind: usize) -> Option<Role> {
        match kind {
            0 => Some(Role::Planner),
            1 => Some(Role::Builder),
            2 => Some(Role::Researcher),
            _ => None,
        }
    }
}
/// Brand-neutral provider accents tuned for the Paper surface.
pub const PROVIDER_COLOR: [Color32; 4] = [
    Color32::from_rgb(190, 94, 58),
    Color32::from_rgb(46, 50, 56),
    Color32::from_rgb(54, 104, 206),
    Color32::from_rgb(108, 102, 81),
];
pub const PROVIDER_ICON: [&str; 4] = ["asterisk", "brain", "sparkle", "square-terminal"];
/// Which header popover is open.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pop {
    Handoffs,
    Roles,
}
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    roles: HashMap<u64, Role>,
    #[serde(default)]
    handoffs: Vec<Handoff>,
}
/// Agent identity and communication state owned by the agents feature.
#[derive(Default)]
pub struct Crew {
    pub roles: HashMap<u64, Role>,
    pub handoffs: Vec<Handoff>,
    path: Option<PathBuf>,
    /// Particle animations along links, newest last.
    pub flows: Vec<flow::Flow>,
    pub popover: Option<(u64, Pop)>,
    /// The pending agent board edit shown in the banner.
    pub edit: Option<crate::agent::BoardEdit>,
    /// Items outlined after Review, with the time the highlight started.
    pub highlight: Option<(Vec<u64>, f64)>,
    /// Deadline for sessions asked to stop before Folio closes.
    pub quitting: Option<f64>,
    /// Captures pin animations at this many seconds after they started.
    pub freeze: Option<f64>,
    /// Display names of sessions seen on any board, for the quit list.
    pub names: HashMap<u64, String>,
    custom: String,
    /// Capture mode progress: 1 waiting for the setup step, 2 waiting to shoot, 3 done.
    capture: u8,
}
impl Crew {
    /// Loads roles and handoffs saved next to the library. A missing file starts empty.
    pub fn load(path: PathBuf) -> Self {
        let saved: Saved = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            roles: saved.roles,
            handoffs: saved.handoffs,
            path: Some(path),
            ..Default::default()
        }
    }
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let saved = Saved {
            roles: self.roles.clone(),
            handoffs: self.handoffs.clone(),
        };
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, serde_json::to_vec_pretty(&saved).unwrap_or_default()).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
    pub fn set_role(&mut self, id: u64, role: Option<Role>) {
        match role {
            Some(r) => self.roles.insert(id, r),
            None => self.roles.remove(&id),
        };
        self.save();
    }
    /// Adds a handoff record, keeping the last 12 per agent and 240 overall.
    pub fn record(&mut self, h: Handoff) {
        let agent = h.agent;
        self.handoffs.push(h);
        let mine: Vec<usize> = self
            .handoffs
            .iter()
            .enumerate()
            .filter(|(_, x)| x.agent == agent)
            .map(|(i, _)| i)
            .collect();
        if mine.len() > 12 {
            self.handoffs.remove(mine[0]);
        }
        if self.handoffs.len() > 240 {
            self.handoffs.remove(0);
        }
        self.save();
    }
}
/// Seconds since the Unix epoch.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
/// Windows "Show animations" turned off, or FOLIO_REDUCED_MOTION=1.
/// Integration note: same signal as the design branch's theme::reduced_motion once merged.
pub fn reduced_motion() -> bool {
    static CACHE: std::sync::Mutex<Option<(Instant, bool)>> = std::sync::Mutex::new(None);
    if let Some(v) = std::env::var_os("FOLIO_REDUCED_MOTION") {
        return v == "1";
    }
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = *c {
        if at.elapsed() < Duration::from_secs(3) {
            return v;
        }
    }
    let mut on: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer we pass.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETCLIENTAREAANIMATION,
            0,
            &mut on as *mut i32 as *mut _,
            0,
        );
    }
    *c = Some((Instant::now(), on == 0));
    on == 0
}
/// Presentation of a session state in the header chip.
pub fn status_style(s: Option<Status>) -> (String, Color32) {
    let soft = Color32::from_rgb(112, 106, 84);
    match s {
        None => ("Not running".into(), soft),
        Some(Status::Starting) => ("Starting".into(), Color32::from_rgb(150, 100, 14)),
        Some(Status::Working) => ("Working".into(), Color32::from_rgb(24, 118, 80)),
        Some(Status::Waiting) => ("Waiting for input".into(), Color32::from_rgb(184, 82, 28)),
        Some(Status::Idle) => ("Idle".into(), soft),
        Some(Status::Exited(code)) => match code {
            Some(0) | None => ("Exited · 0".into(), soft),
            Some(0xC000_013A) => ("Exited · Ctrl+C".into(), soft),
            Some(c) => (format!("Exited · {c}"), Color32::from_rgb(176, 52, 40)),
        },
    }
}
/// A pill-shaped header control with hover, press and focus feedback.
fn pill(ui: &mut Ui, p: &Painter, r: Rect, id: Id, fill: Color32, enabled: bool) -> Response {
    let res = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    let res = if enabled {
        res.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        res
    };
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), res.hovered() && enabled, 0.11);
    let down = ui
        .ctx()
        .animate_bool_with_time(id.with("d"), res.is_pointer_button_down_on(), 0.07);
    let r = r.shrink(down);
    p.rect_filled(r, r.height() / 2., fill.gamma_multiply(1. + hover * 0.7));
    if res.has_focus() {
        p.rect_stroke(r.expand(1.5), r.height() / 2. + 1.5, (1.2, GREEN), StrokeKind::Outside);
    }
    res
}
/// Draws the status indicator: bars while working, a pulse while starting, dots otherwise.
fn indicator(p: &Painter, at: Pos2, s: Option<Status>, col: Color32, z: f32, t: f64, animate: bool) {
    match s {
        Some(Status::Working) => {
            for i in 0..3 {
                let phase = if animate {
                    ((t * 7.5 + i as f64 * 1.1).sin().abs()) as f32
                } else {
                    [0.55, 1., 0.7][i]
                };
                let h = (3. + 7. * phase) * z;
                let x = at.x + (i as f32 - 1.) * 3.6 * z;
                p.line_segment([pos2(x, at.y + h / 2.), pos2(x, at.y - h / 2.)], (2.2 * z, col));
            }
        }
        Some(Status::Starting) => {
            let a = if animate { 0.45 + 0.55 * ((t * 4.).sin() * 0.5 + 0.5) as f32 } else { 1. };
            p.circle_stroke(at, 4.2 * z, (1.6 * z, col.gamma_multiply(a)));
            p.circle_filled(at, 1.8 * z, col);
        }
        Some(Status::Waiting) => {
            p.circle_filled(at, 3.8 * z, col);
            p.circle_stroke(at, 6. * z, (1. * z, col.gamma_multiply(0.45)));
        }
        Some(Status::Exited(_)) => {
            p.rect_filled(Rect::from_center_size(at, vec2(7. * z, 7. * z)), 1.5 * z, col);
        }
        _ => {
            p.circle_stroke(at, 3.6 * z, (1.6 * z, col));
        }
    }
}
/// The terminal pane header: provider mark, name, role badge, live status chip, handoff
/// history and canvas access. `reserve` keeps room for the board's own close button.
#[allow(clippy::too_many_arguments)]
pub fn header(
    ui: &mut Ui,
    p: &Painter,
    o: &Item,
    head: Rect,
    z: f32,
    term: Option<&mut Terminal>,
    crew: &mut Crew,
    notice: &mut String,
    interactive: bool,
    reserve: f32,
) {
    let ctx = ui.ctx().clone();
    let id = o.id;
    let kind = o.kind.min(3);
    let name = o.name().to_string();
    if crew.names.get(&id) != Some(&name) {
        crew.names.insert(id, name.clone());
    }
    let now = ctx.input(|i| i.time);
    let motion = !reduced_motion() && crew.freeze.is_none();
    let cy = head.center().y;
    let tile = Rect::from_center_size(pos2(head.left() + 22. * z, cy), vec2(24. * z, 24. * z));
    p.rect_filled(tile, 7. * z, PROVIDER_COLOR[kind]);
    icon(p, tile.center(), PROVIDER_ICON[kind], 14. * z, CARD);
    let live = term.as_ref().is_some_and(|t| !t.ended);
    let mut term = term;
    let status = term.as_deref_mut().map(|t| t.status());
    if let Some(t) = term.as_deref() {
        match status {
            Some(Status::Working) if motion && o.monitor => {
                ctx.request_repaint_after(Duration::from_millis(33))
            }
            Some(Status::Starting) if motion => ctx.request_repaint_after(Duration::from_millis(50)),
            _ => {
                if let Some(d) = t.status_due() {
                    ctx.request_repaint_after(d + Duration::from_millis(20));
                }
            }
        }
    }
    // Right-side buttons, laid out from the board's close button inwards.
    let mut right = head.right() - reserve;
    let button = |right: &mut f32| {
        *right -= 31. * z;
        Rect::from_center_size(pos2(*right + 14.5 * z, cy), vec2(29. * z, 29. * z))
    };
    // Secondary controls fold away when the board is zoomed far out.
    let roomy = z >= 0.55;
    if interactive && live && roomy {
        if let Some(bridge) = term.as_deref_mut().and_then(|t| t.bridge.as_mut()) {
            let r = button(&mut right);
            if btn(
                ui,
                r,
                "panels-top-left",
                "",
                if bridge.enabled {
                    "Canvas access on · click to pause"
                } else {
                    "Allow this agent to read and edit this board"
                },
                bridge.enabled,
            ) {
                bridge.enabled = !bridge.enabled;
                *notice = if bridge.enabled {
                    "Canvas access on · ask the agent to use Folio canvas"
                } else {
                    "Canvas access paused"
                }
                .into();
            }
        }
    }
    let received = crew.handoffs.iter().filter(|h| h.agent == id).count();
    let mut history = None;
    if interactive && kind < 3 && roomy {
        let r = button(&mut right);
        let open = crew.popover == Some((id, Pop::Handoffs));
        if btn(ui, r, "history", "", "Handoff history", open) {
            crew.popover = if open { None } else { Some((id, Pop::Handoffs)) };
        }
        if received > 0 {
            let badge = r.right_top() + vec2(-2. * z, 4.5 * z);
            p.circle_filled(badge, 6.5 * z, CARD);
            p.circle_filled(badge, 5.5 * z, if open { CARD } else { GREEN });
            p.text(
                badge,
                Align2::CENTER_CENTER,
                received.min(9).to_string(),
                FontId::new(8.5 * z, FontFamily::Name("bold".into())),
                if open { GREEN } else { CARD },
            );
        }
        history = Some(r);
    }
    // Left cluster: name, role, status. Collapse the role and chip before the name.
    let x0 = tile.right() + 9. * z;
    let room = (right - 8. * z - x0).max(0.);
    let bold = FontId::new(14. * z, FontFamily::Name("bold".into()));
    let small = FontId::new(12. * z, FontFamily::Name("bold".into()));
    let role = crew.roles.get(&id).cloned();
    let (label, col) = status_style(status);
    let label = if label.starts_with("Waiting") && room < 330. * z {
        "Needs input".to_string()
    } else {
        label
    };
    let name_w = p.layout_no_wrap(name.clone(), bold.clone(), INK).size().x;
    let role_text = role.as_ref().map(|r| r.name().to_string()).unwrap_or_else(|| "Role".into());
    let role_full = p.layout_no_wrap(role_text.clone(), small.clone(), INK).size().x + 34. * z;
    let chip_full = p.layout_no_wrap(label.clone(), small.clone(), INK).size().x + 32. * z;
    let gap = 7. * z;
    let show_role = kind < 3 && (role.is_some() || interactive);
    let mut role_w = if show_role { role_full } else { 0. };
    let mut chip_w = chip_full;
    let min_name = 46. * z;
    if name_w.min(min_name) + role_w + chip_w + 2. * gap > room {
        chip_w = 24. * z;
    }
    if show_role && name_w.min(min_name) + role_w + chip_w + 2. * gap > room {
        role_w = 26. * z;
    }
    let name_room = (room - role_w - chip_w - 2. * gap).max(0.);
    let mut shown = name.clone();
    let mut w = name_w;
    while w > name_room && shown.chars().count() > 2 {
        shown = library::short(&name, shown.chars().count() - 1);
        w = p.layout_no_wrap(shown.clone(), bold.clone(), INK).size().x;
    }
    p.text(pos2(x0, cy), Align2::LEFT_CENTER, &shown, bold, INK);
    let mut x = x0 + w + gap;
    if show_role {
        let r = Rect::from_min_size(pos2(x, cy - 11. * z), vec2(role_w, 22. * z));
        let tint = role.as_ref().map(Role::color).unwrap_or(SOFT);
        let res = pill(
            ui,
            p,
            r,
            Id::new(("role", id)),
            if role.is_some() { tint.gamma_multiply(0.13) } else { Color32::TRANSPARENT },
            interactive,
        );
        if role.is_none() {
            p.rect_stroke(r, r.height() / 2., (1., LINE), StrokeKind::Inside);
        }
        let glyph = role.as_ref().map(Role::icon).unwrap_or("plus");
        if role_w < role_full {
            icon(p, r.center(), glyph, 12.5 * z, tint);
        } else {
            icon(p, r.left_center() + vec2(14. * z, 0.), glyph, 12.5 * z, tint);
            p.text(r.left_center() + vec2(25. * z, 0.), Align2::LEFT_CENTER, &role_text, small.clone(), tint);
        }
        let open = crew.popover == Some((id, Pop::Roles));
        if res.clicked() {
            crew.popover = if open { None } else { Some((id, Pop::Roles)) };
            if let Some(Role::Custom(s)) = &role {
                crew.custom = s.clone();
            }
        }
        res.on_hover_text(format!("{} · click to change role", role_text));
        if crew.popover == Some((id, Pop::Roles)) {
            role_menu(&ctx, crew, id, r);
        }
        x = r.right() + gap;
    }
    let chip = Rect::from_min_size(pos2(x, cy - 11. * z), vec2(chip_w, 22. * z));
    p.rect_filled(chip, 11. * z, col.gamma_multiply(0.12));
    let dot = chip.left_center() + vec2(if chip_w < chip_full { chip_w / 2. } else { 13. * z }, 0.);
    indicator(p, dot, status, col, z, now, motion && o.monitor);
    if chip_w >= chip_full {
        p.text(chip.left_center() + vec2(24. * z, 0.), Align2::LEFT_CENTER, &label, small, col);
    }
    let detail = match status {
        Some(Status::Exited(Some(c))) => format!("Exited with code {c}"),
        Some(Status::Waiting) => "The agent is asking a question or waiting for approval".into(),
        Some(Status::Working) => "Producing output".into(),
        Some(Status::Starting) => "Starting up".into(),
        Some(Status::Idle) => "Ready for your next message".into(),
        _ => "No live process. Start it from the pane.".into(),
    };
    ui.interact(chip, Id::new(("chip", id)), Sense::hover())
        .on_hover_text(detail);
    // Location, when there is room after the chip.
    let after = chip.right() + 10. * z;
    if right - 8. * z - after > 70. * z {
        let place = Path::new(&o.folder)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let env = if workspace::split(&o.folder).is_some() { "WSL" } else { "Local" };
        let chars = ((right - 8. * z - after) / (6.6 * z)) as usize;
        p.text(
            pos2(after, cy),
            Align2::LEFT_CENTER,
            library::short(&format!("{env} · {place}"), chars.max(4)),
            FontId::proportional(12. * z),
            SOFT,
        );
    }
    let tint = workspace::TINT[o.tint.min(4)];
    p.line_segment(
        [head.left_bottom() + vec2(4., -1.), head.right_bottom() - vec2(4., 1.)],
        (2., tint),
    );
    if let (Some(r), Some((pid, Pop::Handoffs))) = (history, crew.popover) {
        if pid == id {
            flow::handoff_popover(&ctx, crew, id, &name, kind, r);
        }
    }
}
/// The role picker opened from a header badge.
fn role_menu(ctx: &Context, crew: &mut Crew, id: u64, anchor: Rect) {
    let width = 214.;
    let at = pos2(anchor.left(), anchor.bottom() + 6.);
    let current = crew.roles.get(&id).cloned();
    let mut close = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let area = Area::new(Id::new(("role-menu", id)))
        .order(Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            let h = 6. * 36. + 58.;
            let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            let p = ui.painter();
            surface(p, rect, 12, CARD, LINE);
            text(p, rect.left_top() + vec2(14., 20.), "Role", 13., SOFT, true);
            let mut y = rect.top() + 36.;
            let mut options: Vec<Option<Role>> = Role::PRESETS.iter().cloned().map(Some).collect();
            options.push(Some(Role::Custom(crew.custom.clone())));
            options.push(None);
            for opt in options {
                let row = Rect::from_min_size(pos2(rect.left() + 6., y), vec2(width - 12., 34.));
                y += 36.;
                let custom = matches!(opt, Some(Role::Custom(_)));
                let res = ui
                    .interact(row, Id::new(("role-opt", id, y as i32)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let selected = match (&opt, &current) {
                    (Some(Role::Custom(_)), Some(Role::Custom(_))) => true,
                    (a, b) => a == b,
                };
                let hover = ui.ctx().animate_bool_with_time(res.id.with("h"), res.hovered(), 0.1);
                let p = ui.painter();
                if selected || hover > 0. {
                    p.rect_filled(row, 8, if selected { Color32::from_rgb(224, 233, 208) } else { HOVER.gamma_multiply(hover) });
                }
                if res.has_focus() {
                    p.rect_stroke(row, 8, (1.2, GREEN), StrokeKind::Inside);
                }
                let (glyph, tint, label) = match &opt {
                    Some(r) => (r.icon(), r.color(), r.name().to_string()),
                    None => ("circle-dashed", SOFT, "No role".to_string()),
                };
                icon(p, row.left_center() + vec2(16., 0.), glyph, 15., tint);
                if custom {
                    let edit = ui.put(
                        Rect::from_min_max(row.left_top() + vec2(32., 5.), row.right_bottom() - vec2(8., 5.)),
                        TextEdit::singleline(&mut crew.custom)
                            .frame(false)
                            .hint_text("Custom role…")
                            .text_color(INK)
                            .char_limit(24)
                            .font(FontId::proportional(14.)),
                    );
                    if edit.changed() && !crew.custom.trim().is_empty() {
                        crew.roles.insert(id, Role::Custom(crew.custom.trim().to_string()));
                    }
                    if edit.lost_focus() {
                        crew.save();
                    }
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        close = true;
                    }
                } else {
                    text(p, row.left_center() + vec2(32., 0.), &label, 14., INK, selected);
                    if selected {
                        icon(p, row.right_center() - vec2(14., 0.), "check", 14., GREEN);
                    }
                    if res.clicked() {
                        crew.set_role(id, opt.clone());
                        close = true;
                    }
                }
            }
            rect
        });
    let inside = area.inner.expand(4.).contains(ctx.pointer_latest_pos().unwrap_or_default())
        || anchor.contains(ctx.pointer_latest_pos().unwrap_or_default());
    if close || (ctx.input(|i| i.pointer.any_pressed()) && !inside) {
        crew.popover = None;
        crew.save();
    }
}
impl App {
    /// Starts a fresh process for an exited or not-yet-started pane, keeping canvas access.
    pub fn restart(&mut self, id: u64, ctx: &Context) {
        let Some(o) = self.data.items.iter().find(|v| v.id == id) else {
            return;
        };
        let (kind, folder, name) = (o.kind, o.folder.clone(), o.name().to_string());
        let canvas = self
            .terms
            .get(&id)
            .and_then(|t| t.bridge.as_ref())
            .is_some_and(|b| b.enabled);
        self.terms.remove(&id);
        match Terminal::open(kind, Path::new(&folder), ctx.clone(), false, "") {
            Ok(mut t) => {
                if let Some(b) = t.bridge.as_mut() {
                    b.enabled = canvas;
                }
                self.terms.insert(id, t);
                self.focus = Some(id);
                self.notice = format!("{name} restarted");
            }
            Err(e) => self.notice = e,
        }
    }
    /// The quit confirmation: lists live sessions, then stops each one gracefully.
    pub fn quit_modal(&mut self, ctx: &Context, r: Rect) {
        let time = ctx.input(|i| i.time);
        let mut live: Vec<u64> = self
            .terms
            .iter()
            .filter(|(_, t)| !t.ended)
            .map(|(&id, _)| id)
            .collect();
        live.sort();
        if let Some(deadline) = self.crew.quitting {
            let done = self.terms.values_mut().all(|t| {
                t.status();
                t.ended
            });
            if done || time >= deadline {
                for t in self.terms.values_mut() {
                    t.kill();
                }
                self.allow_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(80));
        } else if live.is_empty() {
            self.allow_exit = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let rows = live.len().min(6);
        let size = vec2(472., 176. + rows as f32 * 46. + if live.len() > 6 { 22. } else { 0. });
        let boxr = Rect::from_center_size(r.center(), size);
        ctx.layer_painter(LayerId::new(Order::Middle, Id::new("shade")))
            .rect_filled(r, 0, Color32::from_black_alpha(94));
        let stopping = self.crew.quitting.is_some();
        Area::new(Id::new("quit-dialog"))
            .order(Order::Foreground)
            .fixed_pos(boxr.min)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let root = ui.min_rect().min;
                let at = |x, y| root + vec2(x, y);
                let p = ui.painter().clone();
                surface(&p, Rect::from_min_size(root, size), 22, CARD, LINE);
                let n = live.len();
                text(
                    &p,
                    at(24., 38.),
                    &format!("End {n} live session{}?", if n == 1 { "" } else { "s" }),
                    21.,
                    INK,
                    true,
                );
                text(
                    &p,
                    at(24., 68.),
                    if stopping {
                        "Asking each session to stop · Ctrl+C, then close"
                    } else {
                        "The layout is saved. Each session gets Ctrl+C before it closes."
                    },
                    14.,
                    SOFT,
                    false,
                );
                let list = Rect::from_min_size(at(20., 90.), vec2(size.x - 40., rows as f32 * 46.));
                p.rect_filled(list, 12, Color32::from_rgb(250, 244, 222));
                for (i, id) in live.iter().take(6).enumerate() {
                    let row = Rect::from_min_size(list.min + vec2(0., i as f32 * 46.), vec2(list.width(), 46.));
                    if i > 0 {
                        p.line_segment([row.left_top() + vec2(12., 0.), row.right_top() - vec2(12., 0.)], (1., LINE));
                    }
                    let Some(t) = self.terms.get_mut(id) else { continue };
                    let kind = t.kind;
                    let status = t.status();
                    let tile = Rect::from_center_size(row.left_center() + vec2(24., 0.), vec2(26., 26.));
                    p.rect_filled(tile, 7, PROVIDER_COLOR[kind]);
                    icon(&p, tile.center(), PROVIDER_ICON[kind], 15., CARD);
                    let name = self
                        .crew
                        .names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| NAMES[kind].to_string());
                    text(&p, row.left_center() + vec2(46., -8.), &library::short(&name, 22), 14., INK, true);
                    let role = self.crew.roles.get(id).map(|r| r.name().to_string());
                    let sub = match role {
                        Some(r) => format!("{} · {r}", crate::providers::LABELS[kind]),
                        None => crate::providers::LABELS[kind].to_string(),
                    };
                    text(&p, row.left_center() + vec2(46., 10.), &sub, 12., SOFT, false);
                    let (label, col) = if t.stopping() {
                        ("Stopping…".to_string(), Color32::from_rgb(150, 100, 14))
                    } else {
                        status_style(Some(status))
                    };
                    let w = p.layout_no_wrap(label.clone(), FontId::new(12., FontFamily::Name("bold".into())), col).size().x + 32.;
                    let chip = Rect::from_min_size(pos2(row.right() - 14. - w, row.center().y - 11.), vec2(w, 22.));
                    p.rect_filled(chip, 11, col.gamma_multiply(0.12));
                    indicator(&p, chip.left_center() + vec2(13., 0.), Some(status), col, 1., time, false);
                    text(&p, chip.left_center() + vec2(24., 0.), &label, 12., col, true);
                }
                if live.len() > 6 {
                    text(&p, at(24., 102. + rows as f32 * 46.), &format!("and {} more", live.len() - 6), 13., SOFT, false);
                }
                let bottom = size.y - 58.;
                let cancel = !stopping
                    && (btn(ui, Rect::from_min_size(at(181., bottom), vec2(108., 38.)), "", "Cancel", "", false)
                        || ctx.input(|i| i.key_pressed(Key::Escape)));
                if cancel {
                    self.dialog = None;
                    self.reset();
                    return;
                }
                let label = if stopping {
                    let left = self.terms.values().filter(|t| !t.ended).count();
                    format!("Stopping · {left} left")
                } else {
                    "End sessions".into()
                };
                if btn(ui, Rect::from_min_size(at(295., bottom), vec2(151., 38.)), "", &label, "", true) && !stopping {
                    for t in self.terms.values_mut() {
                        t.stop();
                    }
                    self.crew.quitting = Some(time + 2.6);
                }
            });
    }
    /// The `agents` capture: two real agent sessions with roles, a context handoff in
    /// flight along the links and the handoff history open. No prompt is sent.
    pub fn capture_agents(&mut self, ctx: &Context) {
        let folder = format!("{}/build/terminal-qa", crate::terminal::root());
        let _ = fs::create_dir_all(&folder);
        self.crew.freeze = Some(0.3);
        self.data.library.hidden = true;
        self.data.library.project = "Onboarding redesign".into();
        self.data.items.clear();
        let mut note = Item::new(1, NOTE, -860., -250., folder.clone());
        note.w = 250.;
        note.h = 172.;
        note.body = "Split onboarding into three screens.\nKeep the navbar from the reference.\nShip behind a flag.".into();
        let mut sheet = Item::new(2, SKETCH, -880., -38., folder.clone());
        sheet.w = 290.;
        sheet.h = 208.;
        for (x, y, w, h) in [(18., 14., 254., 30.), (18., 56., 118., 104.), (150., 56., 122., 46.), (150., 114., 122., 46.)] {
            sheet.lines.push(vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]]);
        }
        sheet.lines.push(vec![[30., 29.], [74., 29.]]);
        let mut claude = Item::new(3, 0, -500., -250., folder.clone());
        claude.w = 500.;
        claude.h = 420.;
        claude.monitor = true;
        let mut codex = Item::new(4, 1, 130., -250., folder.clone());
        codex.w = 500.;
        codex.h = 420.;
        codex.monitor = true;
        codex.tint = 1;
        self.data.items = vec![note, sheet, claude, codex];
        self.data.links = vec![(1, 3), (2, 3), (3, 4)];
        self.data.next = 5;
        self.crew.roles.insert(3, Role::Planner);
        self.crew.roles.insert(4, Role::Builder);
        for k in [0, 1] {
            match Terminal::open(k, Path::new(&folder), ctx.clone(), false, "") {
                Ok(mut t) => {
                    if let Some(b) = t.bridge.as_mut() {
                        b.enabled = k == 1;
                    }
                    self.terms.insert(k as u64 + 3, t);
                }
                Err(e) => self.notice = e,
            }
        }
        let now = unix_now();
        let sample = |agent, outgoing, ago: u64, sources: Vec<u64>, names: &[&str], summary: &str, task: &str| Handoff {
            agent,
            outgoing,
            at: now - ago,
            sources,
            names: names.iter().map(|s| s.to_string()).collect(),
            summary: summary.into(),
            task: task.into(),
        };
        self.crew.handoffs = vec![
            sample(4, false, 1500, vec![1], &["Note"], "1 note", "Read the constraints before planning."),
            sample(4, true, 900, vec![5, 6], &["Note 5", "Note 6"], "2 notes added · 2 links", ""),
            sample(4, false, 140, vec![3], &["Claude · Planner"], "1 terminal screen", "Implement the three screens from the plan."),
            sample(3, false, 0, vec![1, 2], &["Split onboarding…", "Sketch 2"], "1 note · 1 sketch", "Plan the onboarding split."),
        ];
        let t = ctx.input(|i| i.time);
        flow::start_context(&mut self.crew, &self.data, 3, t);
        flow::start_context(&mut self.crew, &self.data, 4, t);
        self.crew.popover = Some(if self.shot == "agents-roles" { (3, Pop::Roles) } else { (4, Pop::Handoffs) });
        self.focus = Some(4);
        self.fit(ctx.screen_rect());
    }
}
/// The `shell` capture's command: history to scroll, styles and 16/256/truecolor output.
pub const SHELL_DEMO: &str = concat!(
    "$e=[char]27; 1..36|%{\"history line $_\"}; ",
    "\"$e[1mbold$e[0m $e[3mitalic$e[0m $e[4munderline$e[0m $e[7minverse$e[0m $e[2mdim$e[0m\"; ",
    "\"$e[31mred $e[32mgreen $e[33myellow $e[34mblue $e[35mmagenta $e[36mcyan $e[91mbright red$e[0m\"; ",
    "\"$e[38;5;208m256 orange$e[0m $e[38;2;120;180;255mtruecolor sky$e[0m $e[48;5;22m green field $e[0m\"; ",
    "Write-Output (41+1)\r"
);
impl App {
    /// True once, when a capture mode should take its screenshot: after at least 145
    /// frames and enough wall time for live sessions to start on fast or slow displays.
    pub fn capture_due(&mut self, time: f64) -> bool {
        let wait = match self.shot.as_str() {
            "shell" => 4.5,
            s if s.starts_with("agents") || s == "quit" => 10.,
            _ => 2.4,
        };
        let due = self.crew.capture == 2 && self.frames >= 145 && time >= wait;
        if due {
            self.crew.capture = 3;
        }
        due
    }
    /// Steps of capture modes that need live output first, run once each.
    pub fn capture_tick(&mut self, ctx: &Context) {
        let time = ctx.input(|i| i.time);
        let step = match self.shot.as_str() {
            "shell" => Some(3.2),
            "agents-edit" | "agents-roles" | "quit" => Some(7.5),
            _ => None,
        };
        if self.crew.capture == 0 {
            self.crew.capture = if step.is_some() { 1 } else { 2 };
        }
        if self.crew.capture != 1 || step.is_none_or(|s| time < s) {
            return;
        }
        self.crew.capture = 2;
        match self.shot.as_str() {
            "shell" => {
                if let Some(t) = self.terms.get_mut(&3) {
                    if t.select_rows("bold italic", 2) {
                        t.scroll_back(2);
                    }
                }
            }
            "agents-edit" => {
                self.crew.flows.clear();
                self.crew.popover = None;
                let ops = serde_json::json!({"ops": [
                    ["note", "Screen 1 · Welcome\nScreen 2 · Workspace\nScreen 3 · Invite", 30, 230],
                    ["link", 4, -1],
                    ["sketch", 330, 230, 300, 230],
                    ["rect", -2, 20, 20, 260, 40],
                    ["rect", -2, 20, 76, 120, 100],
                    ["link", 4, -2]
                ]});
                if let Err(e) = self.request(ctx, 4, &ops) {
                    self.notice = e;
                }
                // Captures never save, so keep the undo snapshot that a save would settle.
                self.dirty = false;
                self.fit(ctx.screen_rect());
            }
            "agents-roles" => {
                // Shows the exited state: chip with the exit code and the restart overlay.
                if let Some(t) = self.terms.get_mut(&4) {
                    t.kill();
                }
            }
            "quit" => {
                self.crew.popover = None;
                self.dialog = Some(Dialog::Quit);
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roles_persist_beside_the_library() {
        let path = std::env::temp_dir().join(format!("crew-{}.json", std::process::id()));
        let mut c = Crew::load(path.clone());
        assert!(c.roles.is_empty());
        c.set_role(7, Some(Role::Reviewer));
        c.set_role(8, Some(Role::Custom("QA lead".into())));
        for i in 0..15 {
            c.record(Handoff {
                agent: 7,
                outgoing: false,
                at: i,
                sources: vec![1],
                names: vec![],
                summary: "1 note".into(),
                task: String::new(),
            });
        }
        let back = Crew::load(path.clone());
        assert_eq!(back.roles[&7], Role::Reviewer);
        assert_eq!(back.roles[&8].name(), "QA lead");
        assert_eq!(back.handoffs.len(), 12);
        assert_eq!(back.handoffs[0].at, 3);
        // Older files without the optional fields still load.
        fs::write(&path, br#"{"roles":{"9":"Planner"}}"#).unwrap();
        assert_eq!(Crew::load(path.clone()).roles[&9], Role::Planner);
        fs::remove_file(path).unwrap();
        assert_eq!(status_style(Some(Status::Exited(Some(2)))).0, "Exited · 2");
    }
}
