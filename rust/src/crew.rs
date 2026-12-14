//! Agents as teammates on the board: roles, provider identity, status chips, the terminal
//! pane header, session lifecycle (restart, continue the last conversation, graceful quit),
//! crew templates and the `agents` and `crew` captures.
//!
//! Roles, the handoff history and each pane's resumable conversation persist in
//! `data/crew.json`, keyed by the globally unique item id, so `library.json` and the shared
//! `Item` schema stay untouched. Records of items that no longer exist on any board or in the
//! trash are left out when the file is written.
use super::*;
use crate::flow::{self, Handoff};
use crate::providers::Found;
use crate::relay::Relay;
use crate::terminal::{PaneEvents, Status};
use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    /// Role accent for the active theme: deep on Paper, lifted on Night paper.
    pub fn color(&self) -> Color32 {
        let i = match self {
            Role::Planner => 0,
            Role::Builder => 1,
            Role::Reviewer => 2,
            Role::Researcher => 3,
            Role::Custom(_) => 4,
        };
        t().agents.role[i]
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
pub const PROVIDER_ICON: [&str; 4] = ["asterisk", "brain", "sparkle", "square-terminal"];
/// Brand-neutral provider accents: Claude clay, Codex graphite, Gemini blue, shell olive.
pub fn provider_color(kind: usize) -> Color32 {
    t().agents.provider[kind.min(3)]
}
/// The rounded provider mark: a filled tile with the provider glyph.
pub fn provider_tile(p: &Painter, center: Pos2, size: f32, kind: usize) {
    let r = Rect::from_center_size(center, vec2(size, size));
    p.rect_filled(r, size * 0.29, provider_color(kind));
    icon(p, center, PROVIDER_ICON[kind.min(3)], size * 0.58, t().agents.provider_ink);
}
/// Which header popover is open.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pop {
    Handoffs,
    Roles,
}
/// The conversation a pane can go back to with Continue last conversation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// Provider the conversation belongs to.
    pub kind: usize,
    /// Claude's conversation id, chosen by Folio. Empty for CLIs that pick their own.
    #[serde(default)]
    pub id: String,
    /// Unix seconds when the session started.
    #[serde(default)]
    pub started: u64,
    /// The last restart choice: continue the conversation (true) or start fresh.
    #[serde(default)]
    pub resume: bool,
}
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    roles: HashMap<u64, Role>,
    #[serde(default)]
    handoffs: Vec<Handoff>,
    #[serde(default)]
    sessions: HashMap<u64, Session>,
}
/// Handoffs kept per agent and overall.
const PER_AGENT: usize = 12;
const OVERALL: usize = 240;
/// Agent identity and communication state owned by the agents feature.
#[derive(Default)]
pub struct Crew {
    pub roles: HashMap<u64, Role>,
    pub handoffs: Vec<Handoff>,
    /// Conversations each agent pane can continue.
    pub sessions: HashMap<u64, Session>,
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
    /// Agent-to-agent messages waiting for approval or delivery.
    pub relay: Relay,
    /// A message for the toast line, moved to the app notice each frame.
    pub notice: String,
    /// A pane the board should glide to, asked for by a compact message notice.
    pub zoom: Option<u64>,
    custom: String,
    /// Item ids on any board or in the trash. Records of other ids are not written.
    keep: Option<HashSet<u64>>,
    /// Cheap fingerprint of the boards, to notice closed items.
    sig: (usize, u64, usize, usize),
    /// Capture mode progress: 1 waiting for the setup step, 2 waiting to shoot, 3 done.
    capture: u8,
}
/// Keeps the newest handoffs: `PER_AGENT` per agent and `OVERALL` in total.
fn cap(list: &mut Vec<Handoff>) {
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let mut keep = vec![false; list.len()];
    for (i, h) in list.iter().enumerate().rev() {
        let n = seen.entry(h.agent).or_default();
        *n += 1;
        keep[i] = *n <= PER_AGENT;
    }
    let mut i = 0;
    list.retain(|_| {
        i += 1;
        keep[i - 1]
    });
    let over = list.len().saturating_sub(OVERALL);
    list.drain(..over);
}
impl Crew {
    /// Loads roles, handoffs and sessions saved next to the library. A missing file starts empty.
    pub fn load(path: PathBuf) -> Self {
        let saved: Saved = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut handoffs = saved.handoffs;
        cap(&mut handoffs);
        Self {
            roles: saved.roles,
            handoffs,
            sessions: saved.sessions,
            path: Some(path),
            ..Default::default()
        }
    }
    fn live(&self, id: u64) -> bool {
        self.keep.as_ref().is_none_or(|k| k.contains(&id))
    }
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let saved = Saved {
            roles: self.roles.iter().filter(|(id, _)| self.live(**id)).map(|(k, v)| (*k, v.clone())).collect(),
            handoffs: self.handoffs.iter().filter(|h| self.live(h.agent)).cloned().collect(),
            sessions: self.sessions.iter().filter(|(id, _)| self.live(**id)).map(|(k, v)| (*k, v.clone())).collect(),
        };
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, serde_json::to_vec_pretty(&saved).unwrap_or_default()).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
    /// Updates the set of item ids that exist. Writes the file again when a record's item
    /// went away (closed pane, emptied trash) or came back (undo).
    pub fn prune(&mut self, keep: HashSet<u64>) {
        let ids = self.roles.keys().chain(self.sessions.keys()).chain(self.handoffs.iter().map(|h| &h.agent));
        let changed = ids.into_iter().any(|id| keep.contains(id) != self.live(*id));
        self.names.retain(|id, _| keep.contains(id));
        self.keep = Some(keep);
        if changed {
            self.save();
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
        self.handoffs.push(h);
        cap(&mut self.handoffs);
        self.save();
    }
    /// Notes the live session of an agent pane, so it can be continued later.
    pub fn remember(&mut self, id: u64, t: &Terminal) {
        let rec = self.sessions.get(&id);
        let same = rec.is_some_and(|r| r.kind == t.kind && (t.session.is_empty() || r.id == t.session));
        if same {
            return;
        }
        let old = self.sessions.remove(&id).filter(|r| r.kind == t.kind);
        let keep_id = old.map(|o| o.id).unwrap_or_default();
        self.sessions.insert(
            id,
            Session {
                kind: t.kind,
                id: if t.session.is_empty() { keep_id } else { t.session.clone() },
                started: unix_now(),
                resume: false,
            },
        );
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
/// A random version 4 UUID, the form Claude Code takes for `--session-id`.
pub fn new_uuid() -> String {
    let mut b = rand::random::<u128>().to_be_bytes();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
/// A UUID as Claude writes it: 36 characters of hex digits and dashes.
fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}
/// Claude's transcript folder for sessions started in `folder` (Windows or WSL home).
fn claude_projects(folder: &str) -> Option<PathBuf> {
    if let Some((distro, _)) = workspace::split(folder) {
        let home = crate::providers::wsl_home(&distro)?;
        return Some(PathBuf::from(workspace::unc(&distro, &home)).join(".claude").join("projects"));
    }
    let base = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".claude")))?;
    Some(base.join("projects"))
}
/// Whether Claude saved conversation `id`. None when the folder cannot be checked.
fn transcript(id: &str, folder: &str) -> Option<bool> {
    let dir = claude_projects(folder)?;
    let file = format!("{id}.jsonl");
    let entries = fs::read_dir(&dir).ok()?;
    Some(entries.flatten().any(|e| e.path().join(&file).is_file()))
}
/// Arguments that continue the last conversation of a pane, verified against each CLI's
/// `--help`: Claude `--resume <id>` (or `--continue` without an id), Codex `resume --last`,
/// Gemini `--resume latest`. Also returns the notice to show.
pub fn resume_args(kind: usize, s: Option<&Session>, folder: &str, name: &str) -> (Vec<String>, String) {
    let arg = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match kind {
        0 => match s.map(|s| s.id.as_str()).filter(|id| is_uuid(id)) {
            Some(id) if transcript(id, folder) != Some(false) => {
                (arg(&["--resume", id]), format!("{name} · continuing its last conversation"))
            }
            Some(_) => (vec![], format!("{name} had no saved conversation yet · started a new one")),
            None => (arg(&["--continue"]), format!("{name} · continuing the latest conversation in this folder")),
        },
        1 => (arg(&["resume", "--last"]), format!("{name} · continuing the latest conversation in this folder")),
        2 => (arg(&["--resume", "latest"]), format!("{name} · continuing the latest conversation in this folder")),
        _ => (vec![], format!("{name} restarted")),
    }
}
/// Presentation of a session state in the header chip.
pub fn status_style(s: Option<Status>) -> (String, Color32) {
    let th = t();
    let soft = th.muted;
    let ask = th.agents.ask;
    match s {
        None => ("Not running".into(), soft),
        Some(Status::Starting) => ("Starting".into(), th.warning),
        Some(Status::Working) => ("Working".into(), th.success),
        Some(Status::NeedsInput) => ("Needs input".into(), ask),
        Some(Status::Idle) => ("Idle".into(), soft),
        Some(Status::Exited(code)) => match code {
            Some(0) | None => ("Exited · 0".into(), soft),
            Some(0xC000_013A) => ("Exited · Ctrl+C".into(), soft),
            Some(c) => (format!("Exited · {c}"), th.danger),
        },
    }
}
/// A pill-shaped header control with hover, press and focus feedback.
fn pill(ui: &mut Ui, p: &Painter, r: Rect, id: Id, fill: Color32, enabled: bool) -> Response {
    let res = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    let res = if enabled {
        ux::stop(ui, &res);
        res.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        res
    };
    let hover = motion::fade(ui.ctx(), id.with("h"), res.hovered() && enabled, 0.11);
    let down = motion::fade(ui.ctx(), id.with("d"), res.is_pointer_button_down_on(), 0.07);
    let r = r.shrink(down);
    p.rect_filled(r, r.height() / 2., fill.gamma_multiply(1. + hover * 0.7));
    if res.has_focus() {
        p.rect_stroke(r.expand(1.5), r.height() / 2. + 1.5, (1.2, t().accent), StrokeKind::Outside);
    }
    res
}
/// An icon button in a pane header, scaled with the board. `on` (canvas access granted, a
/// popover open) shows a quiet accent wash and an accent glyph rather than a filled button.
#[allow(clippy::too_many_arguments)]
fn head_button(ui: &mut Ui, p: &Painter, r: Rect, z: f32, ic: &str, tip: &str, hint: &str, on: bool, salt: (&str, u64)) -> bool {
    let th = t();
    let rad = (9. * z).clamp(4., 14.) as u8;
    let wash = motion::fade(ui.ctx(), Id::new(salt).with("on"), on, 0.14);
    if wash > 0. {
        p.rect_filled(r, rad, fade(th.accent_soft, wash));
    }
    // With the wash on, the button draws no glyph of its own; the accent one goes on top.
    let glyph = if wash > 0. { "" } else { ic };
    let res = Btn::icon(glyph).tip(tip).hint(hint).radius(rad).sizes(16. * z, 13. * z).id(salt).show(ui, r);
    if wash > 0. {
        icon(p, r.center(), ic, 16. * z, mix(th.ink, th.accent, wash));
    }
    res.clicked()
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
        Some(Status::NeedsInput) => {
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
    let th = t();
    let id = o.id;
    let kind = o.kind.min(3);
    let name = o.name().to_string();
    if crew.names.get(&id) != Some(&name) {
        crew.names.insert(id, name.clone());
    }
    let now = ctx.input(|i| i.time);
    let motion = !motion::reduced_motion(&ctx) && crew.freeze.is_none();
    let cy = head.center().y;
    let tile = Rect::from_center_size(pos2(head.left() + 22. * z, cy), vec2(24. * z, 24. * z));
    provider_tile(p, tile.center(), 24. * z, kind);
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
            let (tip, hint) = if bridge.enabled {
                ("Canvas access on", "The agent can read and edit this board · click to pause")
            } else {
                ("Canvas access off", "Allow this agent to read and edit this board")
            };
            if head_button(ui, p, r, z, "panels-top-left", tip, hint, bridge.enabled, ("canvas-access", id)) {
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
        let hint = if open { "Close the list" } else { "Context, messages and screen reads this agent took part in" };
        if head_button(ui, p, r, z, "history", "Handoff history", hint, open, ("handoff-history", id)) {
            crew.popover = if open { None } else { Some((id, Pop::Handoffs)) };
        }
        if received > 0 {
            let badge = r.right_top() + vec2(-2. * z, 4.5 * z);
            p.circle_filled(badge, 6.5 * z, th.surface);
            p.circle_filled(badge, 5.5 * z, th.accent);
            p.text(badge, Align2::CENTER_CENTER, received.min(9).to_string(), font(8.5 * z, true), th.accent_ink);
        }
        history = Some(r);
    }
    // Outbox: this agent's messages still waiting for approval or delivery.
    let outbox: Vec<(String, bool)> = crew
        .relay
        .queue
        .iter()
        .filter(|m| m.from.id == id && m.state.open())
        .map(|m| (m.to.label(), m.state == crate::relay::State::Pending))
        .collect();
    if !outbox.is_empty() && z >= 0.4 {
        let tint = if outbox.iter().any(|m| m.1) { th.warning } else { th.accent };
        let count = outbox.len().to_string();
        let w = measure(&ctx, &count, 11. * z, true) + 30. * z;
        right -= w + 4. * z;
        let r = Rect::from_min_size(pos2(right + 2. * z, cy - 11. * z), vec2(w, 22. * z));
        p.rect_filled(r, 11. * z, fade(tint, 0.14));
        icon(p, r.left_center() + vec2(12. * z, 0.), "send-horizontal", 12. * z, tint);
        p.text(r.left_center() + vec2(22. * z, 0.), Align2::LEFT_CENTER, &count, font(11. * z, true), tint);
        let lines: Vec<String> = outbox
            .iter()
            .map(|(to, pending)| format!("To {to} · {}", if *pending { "needs approval" } else { "on its way" }))
            .collect();
        let title = match outbox.len() {
            1 => "1 message waiting".to_string(),
            n => format!("{n} messages waiting"),
        };
        ui.interact(r, Id::new(("outbox", id)), Sense::hover())
            .on_hover_ui(move |ui| tip_ui(ui, &title, &lines.join("\n"), ""));
    }
    // Left cluster: name, role, status. Collapse the role and chip before the name.
    let x0 = tile.right() + 9. * z;
    let room = (right - 8. * z - x0).max(0.);
    let bold = font(14. * z, true);
    let small = font(12. * z, true);
    let role = crew.roles.get(&id).cloned();
    let (label, col) = status_style(status);
    let label = if label.starts_with("Waiting") && room < 330. * z {
        "Needs input".to_string()
    } else {
        label
    };
    let name_w = p.layout_no_wrap(name.clone(), bold.clone(), th.ink).size().x;
    let role_text = role.as_ref().map(|r| r.name().to_string()).unwrap_or_else(|| "Role".into());
    let role_full = p.layout_no_wrap(role_text.clone(), small.clone(), th.ink).size().x + 34. * z;
    let chip_full = p.layout_no_wrap(label.clone(), small.clone(), th.ink).size().x + 32. * z;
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
        w = p.layout_no_wrap(shown.clone(), bold.clone(), th.ink).size().x;
    }
    p.text(pos2(x0, cy), Align2::LEFT_CENTER, &shown, bold, th.ink);
    let mut x = x0 + w + gap;
    if show_role {
        let r = Rect::from_min_size(pos2(x, cy - 11. * z), vec2(role_w, 22. * z));
        let tint = role.as_ref().map(Role::color).unwrap_or(th.muted);
        let res = pill(
            ui,
            p,
            r,
            Id::new(("role", id)),
            if role.is_some() { tint.gamma_multiply(0.14) } else { Color32::TRANSPARENT },
            interactive,
        );
        if role.is_none() {
            p.rect_stroke(r, r.height() / 2., (1., th.line), StrokeKind::Inside);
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
    p.rect_filled(chip, 11. * z, col.gamma_multiply(0.13));
    let dot = chip.left_center() + vec2(if chip_w < chip_full { chip_w / 2. } else { 13. * z }, 0.);
    indicator(p, dot, status, col, z, now, motion && o.monitor);
    if chip_w >= chip_full {
        p.text(chip.left_center() + vec2(24. * z, 0.), Align2::LEFT_CENTER, &label, small, col);
    }
    let detail = match status {
        Some(Status::Exited(Some(c))) => format!("Exited with code {c}"),
        Some(Status::NeedsInput) => "The agent is asking a question or waiting for approval".into(),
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
            th.muted,
        );
    }
    let tint = workspace::tint(o.tint);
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
    let th = t();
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
            elevated(p, rect, 12, th.raised, th.line_soft, 2);
            text(p, rect.left_top() + vec2(14., 20.), "Role", 13., th.muted, true);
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
                if !custom {
                    ux::stop(ui, &res);
                }
                let selected = match (&opt, &current) {
                    (Some(Role::Custom(_)), Some(Role::Custom(_))) => true,
                    (a, b) => a == b,
                };
                let hover = motion::fade(ui.ctx(), res.id.with("h"), res.hovered(), 0.1);
                let p = ui.painter();
                if selected || hover > 0. {
                    p.rect_filled(row, 8, if selected { th.accent_soft } else { fade(th.hover, hover) });
                }
                if res.has_focus() {
                    focus_ring_inside(p, row, 8);
                }
                let (glyph, tint, label) = match &opt {
                    Some(r) => (r.icon(), r.color(), r.name().to_string()),
                    None => ("circle-dashed", th.muted, "No role".to_string()),
                };
                icon(p, row.left_center() + vec2(16., 0.), glyph, 15., tint);
                if custom {
                    let edit = ui.put(
                        Rect::from_min_max(row.left_top() + vec2(32., 5.), row.right_bottom() - vec2(8., 5.)),
                        TextEdit::singleline(&mut crew.custom)
                            .frame(false)
                            .hint_text("Custom role…")
                            .text_color(th.ink)
                            .char_limit(24)
                            .font(FontId::proportional(14.)),
                    );
                    ux::text_stop(ui, &edit);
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
                    text(p, row.left_center() + vec2(32., 0.), &label, 14., th.ink, selected);
                    if selected {
                        icon(p, row.right_center() - vec2(14., 0.), "check", 14., th.accent);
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
/// A terminal pane body with the agents feature on top: the live session (or the start and
/// exit overlays, with Continue last conversation when there is one) and the approval card
/// for messages other agents want to send to this pane.
#[allow(clippy::too_many_arguments)]
pub fn pane(
    ui: &mut Ui,
    p: &Painter,
    o: &Item,
    term: Option<&mut Terminal>,
    crew: &mut Crew,
    body: Rect,
    z: f32,
    scale: f32,
    focus: bool,
    wheel: bool,
) -> PaneEvents {
    let id = o.id;
    let kind = o.kind.min(3);
    let mut term = term;
    let status = match term.as_deref_mut() {
        Some(t) => {
            if kind < 3 && !t.ended {
                crew.remember(id, t);
            }
            Some(t.status())
        }
        None => None,
    };
    let offer = kind < 3 && crew.sessions.get(&id).is_some_and(|s| s.kind == kind);
    let ev = terminal::pane(ui, p, term, id, body, z, scale, focus, wheel, offer);
    if ev.restart && offer {
        if let Some(s) = crew.sessions.get_mut(&id) {
            s.resume = ev.resume;
        }
        crew.save();
    }
    if kind < 3 {
        crate::relay::card(ui, p, body, z, crew, id, status);
    }
    ev
}
/// A member of a crew template: its role and the provider that fills it.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub role: Role,
    pub kind: usize,
    /// Why the member is left out (its CLI is missing), if it is.
    pub skip: Option<String>,
}
/// The default crew for the given provider readiness: Planner on Claude Code, Builder on
/// Codex, Reviewer on Gemini when installed (a second model for review), otherwise on
/// Claude Code. Members whose CLI is missing are marked skipped.
pub fn plan(ready: &[Found; 4]) -> Vec<Member> {
    let usable = |k: usize| !matches!(ready[k], Found::Missing | Found::Failed(_));
    let member = |role: Role, kind: usize| Member {
        role,
        kind,
        skip: (!usable(kind)).then(|| format!("{} is not installed", crate::providers::LABELS[kind])),
    };
    let reviewer = if matches!(ready[2], Found::Ready(_)) || !usable(0) { 2 } else { 0 };
    vec![member(Role::Planner, 0), member(Role::Builder, 1), member(Role::Reviewer, reviewer)]
}
/// Text of the shared brief note a new crew starts with.
pub const BRIEF: &str = "Crew brief: write the goal here.\n\nPlanner splits it into steps for Builder.\nBuilder implements, then asks Reviewer.\nReviewer checks and reports back.\nYou approve every message between them.";
/// Appearance and access for the panes of a new crew, from the picker.
#[derive(Clone, Copy)]
pub struct CrewLook {
    pub canvas: bool,
    pub monitor: bool,
    pub font: usize,
}
impl Default for CrewLook {
    fn default() -> Self {
        Self { canvas: false, monitor: true, font: 0 }
    }
}
impl App {
    /// Opens a crew in the project folder, from the palette. Readiness comes from the
    /// provider cache (Windows or the folder's WSL distribution).
    pub fn new_crew(&mut self, ctx: &Context) {
        let folder = self.data.folder.clone();
        let ready = match workspace::split(&folder) {
            Some((distro, _)) => crate::providers::wsl(&distro, ctx),
            // Settle providers still being detected, so the Reviewer pick is stable.
            None => [0, 1, 2, 3].map(|k| match crate::providers::windows(k) {
                Found::Checking => crate::providers::resolve(k).map(Found::Ready).unwrap_or(Found::Missing),
                f => f,
            }),
        };
        if let Err(e) = self.spawn_crew(ctx, folder, &ready, CrewLook::default()) {
            self.notice = e;
        }
    }
    /// Places a Planner, Builder and Reviewer left to right in `folder`, linked in that
    /// order, with a shared brief note above linked to all three. Canvas access starts off.
    /// Members whose CLI is missing or fails to start are skipped and named in the notice.
    pub fn spawn_crew(&mut self, ctx: &Context, folder: String, ready: &[Found; 4], look: CrewLook) -> Result<(), String> {
        if !Path::new(&folder).is_dir() {
            return Err("Folder unavailable. Choose an existing project root.".into());
        }
        let members = plan(ready);
        let (w, h, gap) = (460., 360., 84.);
        let n = members.iter().filter(|m| m.skip.is_none()).count();
        if n == 0 {
            return Err("Install Claude Code, Codex or Gemini to start a crew".into());
        }
        let row = n as f32 * w + (n as f32 - 1.) * gap;
        let left = self
            .data
            .items
            .iter()
            .map(|v| v.x + v.w + 120.)
            .reduce(f32::max)
            .unwrap_or(-row / 2.);
        let top = 0.;
        let mut skipped: Vec<String> = members.iter().filter_map(|m| m.skip.clone().map(|why| format!("{} skipped · {why}", m.role.name()))).collect();
        let mut placed: Vec<u64> = vec![];
        let mut x = left;
        for m in members.iter().filter(|m| m.skip.is_none()) {
            let id = self.data.next;
            match Terminal::open(m.kind, Path::new(&folder), ctx.clone(), false, "") {
                Ok(mut term) => {
                    if let Some(b) = term.bridge.as_mut() {
                        b.enabled = look.canvas;
                    }
                    self.terms.insert(id, term);
                }
                Err(e) => {
                    skipped.push(format!("{} skipped · {e}", m.role.name()));
                    continue;
                }
            }
            self.data.next += 1;
            let mut item = Item::new(id, m.kind, x, top, folder.clone());
            item.w = w;
            item.h = h;
            item.monitor = look.monitor;
            item.font = look.font;
            item.tint = match m.role {
                Role::Planner => 1,
                Role::Reviewer => 2,
                _ => 0,
            };
            self.data.items.push(item);
            self.crew.roles.insert(id, m.role.clone());
            placed.push(id);
            x += w + gap;
        }
        if placed.is_empty() {
            return Err(skipped.join(" · "));
        }
        let span = x - gap - left;
        let note_id = self.data.next;
        self.data.next += 1;
        let (nw, nh) = (380., 236.);
        // Centers further apart vertically than horizontally make every link leave the
        // note's bottom edge and enter a pane's top edge.
        let note_y = top + h / 2. - span.min(w + gap) - 40. - nh / 2.;
        let mut note = Item::new(note_id, NOTE, left + span / 2. - nw / 2., note_y, folder);
        note.w = nw;
        note.h = nh;
        note.body = BRIEF.into();
        self.data.items.push(note);
        for &id in &placed {
            self.data.links.push((note_id, id));
        }
        for pair in placed.windows(2) {
            self.data.links.push((pair[0], pair[1]));
        }
        self.crew.save();
        self.reset();
        self.focus = placed.first().copied();
        self.ed.selected = placed.clone();
        self.dirty = true;
        self.dialog = None;
        self.fit(ctx.screen_rect());
        let names: Vec<&str> = placed.iter().filter_map(|id| self.crew.roles.get(id).map(|r| r.name())).collect();
        self.notice = if skipped.is_empty() {
            format!("Crew ready · {} · messages between agents wait for your approval", names.join(", "))
        } else {
            format!("Crew ready · {} · {}", names.join(", "), skipped.join(" · "))
        };
        Ok(())
    }
    /// Starts a fresh process for an exited or not-yet-started pane, keeping canvas access.
    /// Continues the last conversation when the person chose Continue on the pane.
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
        let session = self.crew.sessions.get(&id).filter(|s| s.kind == kind && s.resume).cloned();
        let (extra, note) = match &session {
            Some(s) => resume_args(kind, Some(s), &folder, &name),
            None => (vec![], format!("{name} restarted")),
        };
        self.terms.remove(&id);
        match Terminal::launch(kind, Path::new(&folder), ctx.clone(), false, "", &extra) {
            Ok(mut t) => {
                if let Some(b) = t.bridge.as_mut() {
                    b.enabled = canvas;
                }
                self.terms.insert(id, t);
                self.focus = Some(id);
                self.notice = note;
            }
            Err(e) => self.notice = e,
        }
    }
    /// Keeps crew records in step with the boards: drops messages whose endpoints or link
    /// are gone, and leaves records of deleted items out of crew.json.
    pub fn crew_upkeep(&mut self) {
        let lib = &self.data.library;
        let sig = (
            self.data.items.len(),
            self.data.items.iter().fold(0u64, |a, o| a.wrapping_add(o.id.wrapping_mul(0x9E37_79B9_7F4A_7C15))),
            lib.others.iter().map(|p| p.items.len()).sum::<usize>(),
            lib.trash.iter().flat_map(|t| &t.pages).map(|p| p.items.len()).sum::<usize>(),
        );
        if sig != self.crew.sig {
            self.crew.sig = sig;
            let keep: HashSet<u64> = self
                .data
                .items
                .iter()
                .chain(lib.others.iter().flat_map(|p| &p.items))
                .chain(lib.trash.iter().flat_map(|t| &t.pages).flat_map(|p| &p.items))
                .map(|o| o.id)
                .collect();
            self.crew.prune(keep);
        }
        if self.crew.relay.busy() || !self.crew.relay.grants.is_empty() {
            let (items, links) = (&self.data.items, &self.data.links);
            self.crew.relay.revoke(|m| {
                if !items.iter().any(|o| o.id == m.to.id) {
                    Some("the receiving pane was closed")
                } else if !items.iter().any(|o| o.id == m.from.id) {
                    Some("the sending pane was closed")
                } else if !links.contains(&m.link) {
                    Some("the link was removed")
                } else {
                    None
                }
            });
            let links = links.clone();
            self.crew.relay.grants.retain(|&(a, b), _| links.contains(&(a, b)) || links.contains(&(b, a)));
        }
    }
    /// The quit confirmation: lists live sessions, then stops each one gracefully.
    pub fn quit_modal(&mut self, ctx: &Context, r: Rect) {
        let th = t();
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
            .rect_filled(r, 0, th.veil);
        let stopping = self.crew.quitting.is_some();
        let waiting = self.crew.relay.queue.iter().filter(|m| m.state.open()).count();
        Area::new(Id::new("quit-dialog"))
            .order(Order::Foreground)
            .fixed_pos(boxr.min)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let root = ui.min_rect().min;
                let at = |x, y| root + vec2(x, y);
                let p = ui.painter().clone();
                elevated(&p, Rect::from_min_size(root, size), 22, th.raised, th.line_soft, 3);
                let n = live.len();
                text(
                    &p,
                    at(24., 38.),
                    &format!("End {n} live session{}?", if n == 1 { "" } else { "s" }),
                    21.,
                    th.ink,
                    true,
                );
                text(
                    &p,
                    at(24., 68.),
                    &if stopping {
                        "Asking each session to stop · Ctrl+C, then close".to_string()
                    } else if waiting > 0 {
                        format!(
                            "The layout is saved. {waiting} message{} not sent yet will be dropped.",
                            if waiting == 1 { "" } else { "s" }
                        )
                    } else {
                        "The layout is saved. Each session gets Ctrl+C before it closes.".to_string()
                    },
                    14.,
                    th.muted,
                    false,
                );
                let list = Rect::from_min_size(at(20., 90.), vec2(size.x - 40., rows as f32 * 46.));
                p.rect_filled(list, 12, th.sunken);
                for (i, id) in live.iter().take(6).enumerate() {
                    let row = Rect::from_min_size(list.min + vec2(0., i as f32 * 46.), vec2(list.width(), 46.));
                    if i > 0 {
                        p.line_segment([row.left_top() + vec2(12., 0.), row.right_top() - vec2(12., 0.)], (1., th.line_soft));
                    }
                    let Some(t) = self.terms.get_mut(id) else { continue };
                    let kind = t.kind;
                    let status = t.status();
                    provider_tile(&p, row.left_center() + vec2(24., 0.), 26., kind);
                    let name = self
                        .crew
                        .names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| NAMES[kind].to_string());
                    text(&p, row.left_center() + vec2(46., -8.), &library::short(&name, 22), 14., th.ink, true);
                    let role = self.crew.roles.get(id).map(|r| r.name().to_string());
                    let sub = match role {
                        Some(r) => format!("{} · {r}", crate::providers::LABELS[kind]),
                        None => crate::providers::LABELS[kind].to_string(),
                    };
                    text(&p, row.left_center() + vec2(46., 10.), &sub, 12., th.muted, false);
                    let (label, col) = if t.stopping() {
                        ("Stopping…".to_string(), th.warning)
                    } else {
                        status_style(Some(status))
                    };
                    let w = measure(ui.ctx(), &label, 12., true) + 32.;
                    let chip = Rect::from_min_size(pos2(row.right() - 14. - w, row.center().y - 11.), vec2(w, 22.));
                    p.rect_filled(chip, 11, col.gamma_multiply(0.13));
                    indicator(&p, chip.left_center() + vec2(13., 0.), Some(status), col, 1., time, false);
                    text(&p, chip.left_center() + vec2(24., 0.), &label, 12., col, true);
                }
                if live.len() > 6 {
                    text(&p, at(24., 102. + rows as f32 * 46.), &format!("and {} more", live.len() - 6), 13., th.muted, false);
                }
                let bottom = size.y - 58.;
                let cancel = !stopping
                    && (Btn::new("", "Cancel")
                        .tone(Tone::Soft)
                        .radius(12)
                        .tip("Keep the sessions running")
                        .key("Esc")
                        .id("quit-cancel")
                        .show(ui, Rect::from_min_size(at(181., bottom), vec2(108., 38.)))
                        .clicked()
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
                let end = Btn::new("", &label)
                    .tone(Tone::Primary)
                    .radius(12)
                    .tip("Send Ctrl+C to every session, then close Folio")
                    .key("Enter")
                    .enabled(!stopping)
                    .id("quit-end")
                    .show(ui, Rect::from_min_size(at(295., bottom), vec2(151., 38.)))
                    .clicked()
                    || (!stopping && ctx.input(|i| i.key_pressed(Key::Enter)));
                if end && !stopping {
                    self.end_sessions(time);
                }
            });
    }
    /// Starts closing: messages that were not typed yet are dropped (never typed into a pane
    /// that is shutting down), then every session gets Ctrl+C.
    pub fn end_sessions(&mut self, time: f64) {
        self.crew.relay.revoke(|_| Some("Folio closed before it was sent"));
        for t in self.terms.values_mut() {
            t.stop();
        }
        self.crew.quitting = Some(time + 2.6);
    }
    /// The `agents` capture: two real agent sessions with roles, a context handoff in
    /// flight along the links, the Planner's message to the Builder waiting on its approval
    /// card and the handoff history open. No prompt is sent and nothing is delivered.
    pub fn capture_agents(&mut self, ctx: &Context) {
        if self.shot.starts_with("crew") {
            return self.capture_crew(ctx);
        }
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
        let sample = |agent, outgoing, ago: u64, sources: Vec<u64>, names: &[&str], summary: &str, task: &str, kind| Handoff {
            agent,
            outgoing,
            at: now - ago,
            sources,
            names: names.iter().map(|s| s.to_string()).collect(),
            summary: summary.into(),
            task: task.into(),
            kind,
        };
        self.crew.handoffs = vec![
            sample(4, false, 1500, vec![1], &["Note"], "1 note", "Read the constraints before planning.", flow::CONTEXT),
            sample(4, true, 900, vec![5, 6], &["Note 5", "Note 6"], "2 notes added · 2 links", "", flow::CONTEXT),
            sample(3, false, 600, vec![4], &["Codex · Builder"], "Read Codex's screen", "", flow::READ),
            sample(3, true, 420, vec![4], &["Codex · Builder"], "Message to Codex", "Start with the Welcome screen; the plan is in the brief.", flow::MESSAGE),
            sample(4, false, 420, vec![3], &["Claude Code · Planner"], "Message from Claude Code", "Start with the Welcome screen; the plan is in the brief.", flow::MESSAGE),
            sample(3, false, 0, vec![1, 2], &["Split onboarding…", "Sketch 2"], "1 note · 1 sketch", "Plan the onboarding split.", flow::CONTEXT),
        ];
        let t = ctx.input(|i| i.time);
        flow::start_context(&mut self.crew, &self.data, 3, t);
        // The Planner asks the Builder to start: the message waits for approval on the
        // Builder's pane. The capture never approves it, so nothing is typed.
        let relay = matches!(self.shot.as_str(), "agents" | "agents-narrow" | "agents-relay");
        if relay {
            let planner = crate::relay::Peer { id: 3, kind: 0, name: "Claude Code".into(), role: Some(Role::Planner) };
            let builder = crate::relay::Peer { id: 4, kind: 1, name: "Codex".into(), role: Some(Role::Builder) };
            let text = "Plan is ready. Implement screen 1 (Welcome) first: hero, two CTAs, keep the navbar from the reference sketch. Put it behind the onboarding_v2 flag and tell Reviewer when the tests pass.";
            match self.crew.relay.submit(planner.clone(), builder.clone(), (3, 4), text, t) {
                // agents-relay: the user is editing that message, and the Builder's earlier
                // question rides an auto-approved link, held while the Planner is busy.
                Ok(id) if self.shot == "agents-relay" => {
                    self.crew.relay.draft = Some((id, format!("{text}\nSkip the animation for now.")));
                    self.crew.relay.set_auto(4, 3, true);
                    let ask = "Does the Welcome screen keep the old footer links?";
                    if let Err(e) = self.crew.relay.submit(builder, planner, (3, 4), ask, t) {
                        self.notice = e;
                    }
                }
                Ok(_) => {}
                Err(e) => self.notice = e,
            }
        } else {
            flow::start_context(&mut self.crew, &self.data, 4, t);
        }
        self.crew.popover = match self.shot.as_str() {
            "agents-roles" => Some((3, Pop::Roles)),
            "agents-relay" => None,
            "agents" | "agents-narrow" => Some((3, Pop::Handoffs)),
            _ => Some((4, Pop::Handoffs)),
        };
        self.focus = Some(4);
        self.fit(ctx.screen_rect());
    }
    /// The `crew` capture: a crew freshly opened from the template in a QA folder, with the
    /// brief note linked to all three agents. No prompt is sent.
    pub fn capture_crew(&mut self, ctx: &Context) {
        let folder = format!("{}/build/terminal-qa", crate::terminal::root());
        let _ = fs::create_dir_all(&folder);
        self.data.library.hidden = true;
        self.data.library.project = "Checkout revamp".into();
        self.data.items.clear();
        self.data.links.clear();
        self.data.next = 1;
        let ready = [0, 1, 2, 3].map(|k| match crate::providers::resolve(k) {
            Ok(l) => Found::Ready(l),
            Err(_) => Found::Missing,
        });
        if let Err(e) = self.spawn_crew(ctx, folder, &ready, CrewLook::default()) {
            self.notice = e;
        }
        self.ed.selected.clear();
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
            s if s.starts_with("agents") || s.starts_with("crew") || s == "quit" => 10.,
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
        if self.shot.starts_with("picker-crew") && self.crew.capture == 0 {
            // The picker with the crew template chosen.
            crate::providers::warm();
            self.open_setup(false);
            self.chosen = workspace::CREW;
        }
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
    fn h(agent: u64, at: u64) -> Handoff {
        Handoff {
            agent,
            outgoing: false,
            at,
            sources: vec![1],
            names: vec![],
            summary: "1 note".into(),
            task: String::new(),
            kind: flow::CONTEXT,
        }
    }
    #[test]
    fn roles_persist_beside_the_library() {
        let path = std::env::temp_dir().join(format!("crew-{}.json", std::process::id()));
        let mut c = Crew::load(path.clone());
        assert!(c.roles.is_empty());
        c.set_role(7, Some(Role::Reviewer));
        c.set_role(8, Some(Role::Custom("QA lead".into())));
        for i in 0..15 {
            c.record(h(7, i));
        }
        c.sessions.insert(7, Session { kind: 0, id: new_uuid(), started: 1, resume: true });
        c.save();
        let back = Crew::load(path.clone());
        assert_eq!(back.roles[&7], Role::Reviewer);
        assert_eq!(back.roles[&8].name(), "QA lead");
        assert_eq!(back.handoffs.len(), 12);
        assert_eq!(back.handoffs[0].at, 3);
        assert!(back.sessions[&7].resume && is_uuid(&back.sessions[&7].id));
        // Closing pane 7 leaves its records out of the file; pane 8 stays.
        let mut c = back;
        c.prune(HashSet::from([8]));
        let pruned = Crew::load(path.clone());
        assert!(!pruned.roles.contains_key(&7) && pruned.roles.contains_key(&8));
        assert!(pruned.handoffs.is_empty() && pruned.sessions.is_empty());
        // Undo can bring the pane back: the records are still in memory and saved again.
        c.prune(HashSet::from([7, 8]));
        assert_eq!(Crew::load(path.clone()).handoffs.len(), 12);
        // Older files without the optional fields still load, and long histories are capped.
        fs::write(&path, br#"{"roles":{"9":"Planner"}}"#).unwrap();
        assert_eq!(Crew::load(path.clone()).roles[&9], Role::Planner);
        let many: Vec<Handoff> = (0..400).map(|i| h(i % 40, i)).collect();
        fs::write(&path, serde_json::to_vec(&serde_json::json!({"handoffs": many})).unwrap()).unwrap();
        let capped = Crew::load(path.clone()).handoffs;
        assert_eq!(capped.len(), OVERALL);
        assert_eq!(capped.last().unwrap().at, 399, "the newest survive");
        fs::remove_file(path).unwrap();
        assert_eq!(status_style(Some(Status::Exited(Some(2)))).0, "Exited · 2");
    }
    #[test]
    fn resume_flags_match_each_cli() {
        let id = new_uuid();
        assert!(is_uuid(&id) && id.as_bytes()[14] == b'4', "{id}");
        assert!(!is_uuid("--resume") && !is_uuid(&format!("{id};rm")));
        let s = |kind, id: &str| Session { kind, id: id.into(), started: 1, resume: true };
        let folder = std::env::temp_dir().display().to_string();
        let (codex, _) = resume_args(1, Some(&s(1, "")), &folder, "Codex");
        assert_eq!(codex, ["resume", "--last"]);
        let (gemini, _) = resume_args(2, Some(&s(2, "")), &folder, "Gemini");
        assert_eq!(gemini, ["--resume", "latest"]);
        let (claude, _) = resume_args(0, Some(&s(0, "")), &folder, "Claude");
        assert_eq!(claude, ["--continue"], "no id: the latest conversation in the folder");
        // An id Claude never saved (nothing was said) starts a new conversation instead.
        let (fresh, note) = resume_args(0, Some(&s(0, &new_uuid())), &folder, "Claude");
        assert!(fresh.is_empty() && note.contains("no saved conversation"), "{note}");
        // A tampered id is never passed to the CLI.
        let (bad, _) = resume_args(0, Some(&s(0, "x; rm -rf /")), &folder, "Claude");
        assert_eq!(bad, ["--continue"]);
    }
    #[test]
    fn crew_plan_skips_missing_clis() {
        let ready = |a: bool, b: bool, c: bool| {
            let f = |on: bool| if on { Found::Ready(crate::providers::Launch::default()) } else { Found::Missing };
            [f(a), f(b), f(c), f(true)]
        };
        let roles = |m: &[Member]| m.iter().map(|m| (m.role.name().to_string(), m.kind, m.skip.is_some())).collect::<Vec<_>>();
        let all = plan(&ready(true, true, true));
        assert_eq!(roles(&all), [("Planner".into(), 0, false), ("Builder".into(), 1, false), ("Reviewer".into(), 2, false)]);
        let no_gemini = plan(&ready(true, true, false));
        assert_eq!(no_gemini[2].kind, 0, "Reviewer falls back to Claude Code");
        let no_codex = plan(&ready(true, false, false));
        assert!(no_codex[1].skip.as_deref().is_some_and(|s| s.contains("Codex")));
        let only_gemini = plan(&ready(false, false, true));
        assert_eq!(roles(&only_gemini)[2], ("Reviewer".into(), 2, false));
        assert!(only_gemini[0].skip.is_some());
    }
}
