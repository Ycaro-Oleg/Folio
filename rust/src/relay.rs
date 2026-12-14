//! Agent-to-agent messages over links.
//!
//! An agent asks, through the Folio MCP `message` tool, to type a message into another agent
//! terminal it is linked to. Nothing reaches the other agent until the user approves it on a
//! card docked to the receiving pane: Approve, Edit, Decline, plus an auto-approve switch for
//! that link which lasts this session and at most [`AUTO_TURNS`] messages before asking again.
//! Approved messages are pasted into the destination's prompt once it is ready for input
//! (bracketed paste when the program enabled it), submitted with Enter after the echo settles,
//! recorded as handoffs on both agents and animated along the link.
//!
//! The `terminals` tool lists the agent terminals linked to the caller and reads one's visible
//! screen; every read is recorded and animated too. Shells, other items and unlinked terminals
//! are never reachable. Exchanges are bounded by length, rate and queue size.
use super::*;
use crate::crew::{provider_tile, Crew, Role};
use crate::flow::{self, Edge, Flow, Handoff};
use crate::terminal::Status;
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use serde_json::{json, Value};

/// Longest message, in characters.
pub const MAX_TEXT: usize = 4000;
/// Seconds between two messages from the same agent.
pub const MIN_GAP: f64 = 3.;
/// Messages one agent can have waiting for a decision or for delivery.
pub const MAX_WAITING: usize = 3;
/// Messages auto-approved on one link before the card asks again.
pub const AUTO_TURNS: u32 = 5;
/// Longest screen text the `terminals` tool returns, in bytes (the end of the screen wins).
pub const MAX_SCREEN: usize = 8000;
/// Finished messages kept for the senders' outboxes.
const KEEP_DONE: usize = 24;
/// Seconds within which repeated reads of the same screen share one history record.
const READ_COALESCE: f64 = 60.;

/// The text field of a card being edited. Terminals ignore the keyboard while it has focus.
pub fn edit_id() -> Id {
    Id::new("relay-edit")
}
/// Whether the approval editor had keyboard focus at the end of the last frame. egui drops
/// focus as soon as Escape is pressed, so the Escape layer asks this instead.
pub fn editing_focused(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(edit_id().with("focused"))).unwrap_or(false)
}

/// One side of a message as the card shows it, captured when the message is queued.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peer {
    pub id: u64,
    pub kind: usize,
    pub name: String,
    pub role: Option<Role>,
}
impl Peer {
    /// "Claude · Planner", or just the name without a role.
    pub fn label(&self) -> String {
        match &self.role {
            Some(r) => format!("{} · {}", self.name, r.name()),
            None => self.name.clone(),
        }
    }
}

/// Where a message is in its life.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Waiting for the user's decision on the receiving pane.
    Pending,
    /// Approved: typed into the destination as soon as it is ready for input.
    Approved,
    /// Pasted at this time; Enter follows once the destination's echo settles.
    Typed(f64),
    Delivered,
    Declined,
    Failed(String),
}
impl State {
    /// Still needs the user or delivery.
    pub fn open(&self) -> bool {
        matches!(self, State::Pending | State::Approved | State::Typed(_))
    }
    pub fn label(&self) -> String {
        match self {
            State::Pending => "waiting for the user's approval".into(),
            State::Approved => "approved, waiting for the receiver to be ready".into(),
            State::Typed(_) => "being typed".into(),
            State::Delivered => "delivered".into(),
            State::Declined => "declined by the user".into(),
            State::Failed(why) => format!("not delivered: {why}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: u64,
    pub from: Peer,
    pub to: Peer,
    /// The stored link the message travels along.
    pub link: (u64, u64),
    pub text: String,
    pub state: State,
    /// egui time when it was queued.
    pub queued: f64,
    /// Approved without asking, under the link's auto-approve switch.
    pub auto: bool,
    /// Auto-approval on this link ran out just before this message.
    pub paused: bool,
    /// The user chose Send now while the destination did not look ready.
    pub forced: bool,
    pub edited: bool,
    /// The destination session the paste went into: Enter goes to that session only.
    pub session: u64,
}

/// Auto-approval for one direction of a link, for this session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grant {
    pub on: bool,
    /// Messages auto-approved since the switch was turned on.
    pub used: u32,
    /// The last turn ran out; the next card says so.
    pub paused: bool,
}

/// What the delivery loop needs to know about a destination terminal.
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub alive: bool,
    pub status: Status,
    /// Seconds since the program last printed.
    pub quiet: f64,
}
impl Probe {
    pub fn gone() -> Self {
        Self { alive: false, status: Status::Exited(None), quiet: 0. }
    }
}
/// A side effect the app performs on a destination terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Paste(u64),
    Enter(u64),
}

/// The message queue, link grants and rate limits.
#[derive(Default)]
pub struct Relay {
    pub queue: Vec<Message>,
    pub grants: HashMap<(u64, u64), Grant>,
    last: HashMap<u64, f64>,
    serial: u64,
    /// A card in edit mode: (message, draft text).
    pub draft: Option<(u64, String)>,
    reads: HashMap<(u64, u64), f64>,
}

/// Removes control characters (newlines and tabs stay) and checks the length.
pub fn clean(text: &str) -> Result<String, String> {
    let s: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let s = s.trim().to_string();
    let n = s.chars().count();
    if n == 0 {
        return Err("Write a message first".into());
    }
    if n > MAX_TEXT {
        return Err(format!("Keep messages under {MAX_TEXT} characters (this one has {n})"));
    }
    Ok(s)
}

/// The stored link between two agent terminals, oriented from `from` to `to` when both
/// directions exist. Refuses shells, other items, unknown ids and unlinked pairs.
pub fn route(items: &[Item], links: &[(u64, u64)], from: u64, to: u64) -> Result<(u64, u64), String> {
    if from == to {
        return Err("That terminal is you; pick a linked one from terminals".into());
    }
    match items.iter().find(|o| o.id == to).map(|o| o.kind) {
        None => return Err(format!("No item {to} on this board")),
        Some(3) => return Err("Shell terminals do not take agent messages".into()),
        Some(k) if k >= SKETCH => return Err(format!("Item {to} is not an agent terminal")),
        _ => {}
    }
    if !items.iter().any(|o| o.id == from && o.kind < 3) {
        return Err("Only agent terminals can send messages".into());
    }
    [(from, to), (to, from)]
        .into_iter()
        .find(|l| links.contains(l))
        .ok_or_else(|| format!("Terminal {to} is not linked to you. Ask the user to link the two panes on the board"))
}

/// Agent terminals linked to `me`, with the link direction as seen from `me`.
pub fn linked(items: &[Item], links: &[(u64, u64)], me: u64) -> Vec<(u64, &'static str)> {
    let mut out: Vec<(u64, &'static str)> = vec![];
    for o in items.iter().filter(|o| o.kind < 3 && o.id != me) {
        let to = links.contains(&(me, o.id));
        let from = links.contains(&(o.id, me));
        let dir = match (to, from) {
            (true, true) => "both ways",
            (true, false) => "you → them",
            (false, true) => "them → you",
            _ => continue,
        };
        out.push((o.id, dir));
    }
    out.sort_by_key(|o| o.0);
    out
}

/// What the receiving program gets: who sent it, the text, and how to answer. Line breaks are
/// kept only when the program accepts bracketed paste (otherwise each would submit early).
pub fn compose(m: &Message, bracketed: bool) -> String {
    let who = match &m.from.role {
        Some(r) => format!("{} ({}, terminal {})", m.from.name, r.name(), m.from.id),
        None => format!("{} (terminal {})", m.from.name, m.from.id),
    };
    let body = format!(
        "[Folio] Message from {who}:\n{}\n[Reply with the Folio message tool, to: {}]",
        m.text, m.from.id
    );
    if bracketed {
        body
    } else {
        body.replace("\r\n", " ").replace(['\n', '\r'], " ")
    }
}

impl Relay {
    /// Messages from `from` still waiting for a decision or delivery.
    pub fn waiting(&self, from: u64) -> usize {
        self.queue.iter().filter(|m| m.from.id == from && m.state.open()).count()
    }
    pub fn find(&self, id: u64) -> Option<&Message> {
        self.queue.iter().find(|m| m.id == id)
    }
    fn get(&mut self, id: u64) -> Option<&mut Message> {
        self.queue.iter_mut().find(|m| m.id == id)
    }
    /// Anything to deliver or decide.
    pub fn busy(&self) -> bool {
        self.queue.iter().any(|m| m.state.open())
    }
    /// Messages to deliver (approved or being typed).
    pub fn in_flight(&self) -> bool {
        self.queue.iter().any(|m| matches!(m.state, State::Approved | State::Typed(_)))
    }
    /// Open messages for one destination, oldest first.
    pub fn inbox(&self, to: u64) -> Vec<&Message> {
        self.queue.iter().filter(|m| m.to.id == to && m.state.open()).collect()
    }
    pub fn grant(&self, from: u64, to: u64) -> Grant {
        self.grants.get(&(from, to)).copied().unwrap_or_default()
    }
    /// Turns auto-approval for messages from `from` to `to` on or off.
    pub fn set_auto(&mut self, from: u64, to: u64, on: bool) {
        let g = self.grants.entry((from, to)).or_default();
        *g = Grant { on, used: 0, paused: false };
    }
    /// Queues a message after the rate, queue and length checks. Under an active grant it is
    /// approved at once; the turn after the last one asks again.
    pub fn submit(&mut self, from: Peer, to: Peer, link: (u64, u64), text: &str, now: f64) -> Result<u64, String> {
        let text = clean(text)?;
        if let Some(&last) = self.last.get(&from.id) {
            if now - last < MIN_GAP {
                return Err(format!(
                    "Too fast: wait {:.0} s between messages",
                    (MIN_GAP - (now - last)).ceil().max(1.)
                ));
            }
        }
        if self.waiting(from.id) >= MAX_WAITING {
            return Err(format!(
                "{MAX_WAITING} of your messages are still waiting for the user. Check them with the terminals tool before sending more"
            ));
        }
        let g = self.grants.entry((from.id, to.id)).or_default();
        let paused = std::mem::take(&mut g.paused);
        let auto = g.on && g.used < AUTO_TURNS;
        if auto {
            g.used += 1;
            if g.used >= AUTO_TURNS {
                *g = Grant { on: false, used: 0, paused: true };
            }
        }
        self.serial += 1;
        self.last.insert(from.id, now);
        self.queue.push(Message {
            id: self.serial,
            from,
            to,
            link,
            text,
            state: if auto { State::Approved } else { State::Pending },
            queued: now,
            auto,
            paused,
            forced: false,
            edited: false,
            session: 0,
        });
        self.trim();
        Ok(self.serial)
    }
    /// Approves a pending message, with the draft text when the card was being edited.
    pub fn approve(&mut self, id: u64) -> Result<(), String> {
        let draft = self.draft.take_if(|d| d.0 == id).map(|d| d.1);
        let edited = match draft {
            Some(d) => Some(clean(&d)?),
            None => None,
        };
        let m = self.get(id).ok_or("Message gone")?;
        if m.state != State::Pending {
            return Err("Already decided".into());
        }
        if let Some(text) = edited {
            m.edited = text != m.text;
            m.text = text;
        }
        m.state = State::Approved;
        Ok(())
    }
    /// Declines a pending message, or cancels one that is approved but not typed yet.
    pub fn decline(&mut self, id: u64) {
        if self.draft.as_ref().is_some_and(|d| d.0 == id) {
            self.draft = None;
        }
        if let Some(m) = self.get(id).filter(|m| matches!(m.state, State::Pending | State::Approved)) {
            m.state = State::Declined;
        }
        self.trim();
    }
    /// Types an approved message now, even if the destination does not look ready.
    pub fn send_now(&mut self, id: u64) {
        if let Some(m) = self.get(id).filter(|m| m.state == State::Approved) {
            m.forced = true;
        }
    }
    pub fn fail(&mut self, id: u64, why: impl Into<String>) {
        if let Some(m) = self.get(id).filter(|m| m.state.open()) {
            m.state = State::Failed(why.into());
        }
        self.trim();
    }
    /// Records which destination session received the paste.
    pub fn typed_into(&mut self, id: u64, session: u64) {
        if let Some(m) = self.get(id) {
            m.session = session;
        }
    }
    /// The Enter that completes a delivery could not be sent.
    pub fn not_entered(&mut self, id: u64, why: impl Into<String>) {
        if let Some(m) = self.get(id).filter(|m| m.state == State::Delivered) {
            m.state = State::Failed(why.into());
        }
    }
    /// Fails open messages that `keep` rejects (closed terminals, removed links).
    pub fn revoke(&mut self, keep: impl Fn(&Message) -> Option<&'static str>) {
        for m in self.queue.iter_mut().filter(|m| m.state.open()) {
            if let Some(why) = keep(m) {
                m.state = State::Failed(why.into());
            }
        }
        if self.draft.as_ref().is_some_and(|d| self.find(d.0).is_none_or(|m| !m.state.open())) {
            self.draft = None;
        }
        self.grants.retain(|_, g| g.on || g.paused);
    }
    /// Advances deliveries. One message per destination is typed at a time, and a message is
    /// typed only when the destination is idle (not working, starting, or asking the user a
    /// question) unless the user chose Send now. Enter follows the paste once the program has
    /// been quiet briefly, or after four seconds.
    pub fn tick(&mut self, now: f64, mut probe: impl FnMut(u64) -> Probe) -> Vec<Step> {
        let mut steps = vec![];
        let mut typing: Vec<u64> = self
            .queue
            .iter()
            .filter(|m| matches!(m.state, State::Typed(_)))
            .map(|m| m.to.id)
            .collect();
        for m in self.queue.iter_mut() {
            match m.state {
                State::Approved => {
                    if typing.contains(&m.to.id) {
                        continue;
                    }
                    let p = probe(m.to.id);
                    if !p.alive {
                        m.state = State::Failed(format!("{} is not running", m.to.name));
                    } else if m.forced || p.status == Status::Idle {
                        m.state = State::Typed(now);
                        typing.push(m.to.id);
                        steps.push(Step::Paste(m.id));
                    }
                }
                State::Typed(at) => {
                    let p = probe(m.to.id);
                    if !p.alive {
                        m.state = State::Failed(format!("{} stopped before the message was sent", m.to.name));
                    } else if (now - at >= 0.45 && p.quiet >= 0.3) || now - at >= 4. {
                        m.state = State::Delivered;
                        steps.push(Step::Enter(m.id));
                    }
                }
                _ => {}
            }
        }
        self.trim();
        steps
    }
    /// Keeps open messages and the latest finished ones.
    fn trim(&mut self) {
        let done = self.queue.iter().filter(|m| !m.state.open()).count();
        let mut drop = done.saturating_sub(KEEP_DONE);
        self.queue.retain(|m| {
            if drop > 0 && !m.state.open() {
                drop -= 1;
                false
            } else {
                true
            }
        });
    }
}

/// A small switch scaled with the board. Returns the response of the whole row.
fn auto_switch(ui: &mut Ui, r: Rect, on: bool, id: Id, s: f32, label: &str) -> Response {
    let th = t();
    let res = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ux::stop(ui, &res);
    let k = motion::fade(ui.ctx(), id.with("k"), on, 0.16);
    let hover = motion::fade(ui.ctx(), id.with("h"), res.hovered(), 0.1);
    let p = ui.painter();
    let track = Rect::from_min_size(r.left_center() - vec2(0., 8.5 * s), vec2(30. * s, 17. * s));
    p.rect_filled(track, 8.5 * s, mix(mix(th.line, th.faint, hover * 0.5), th.accent, k));
    let knob = pos2(track.left() + 8.5 * s + 13. * s * k, track.center().y);
    p.circle_filled(knob, 6.5 * s, if th.dark { th.ink } else { th.raised });
    if res.has_focus() {
        focus_ring(p, track, (8.5 * s) as u8, th.accent);
    }
    p.text(
        pos2(track.right() + 8. * s, r.center().y),
        Align2::LEFT_CENTER,
        label,
        font(12. * s, false),
        mix(th.muted, th.ink, hover),
    );
    res
}

/// Provider tile, name and role pill. Returns the right edge.
fn person(p: &Painter, at: Pos2, peer: &Peer, s: f32, pill: bool, room: f32) -> f32 {
    let th = t();
    provider_tile(p, at + vec2(10. * s, 0.), 20. * s, peer.kind);
    let x = at.x + 26. * s;
    let name = flow::fit(p, &peer.name, font(13.5 * s, true), room.max(24. * s));
    let r = label(p, pos2(x, at.y), Align2::LEFT_CENTER, &name, 13.5 * s, th.ink, true);
    let mut right = r.right();
    if let Some(role) = peer.role.as_ref().filter(|_| pill) {
        let w = measure(p.ctx(), role.name(), 11. * s, true) + 14. * s;
        let pr = Rect::from_min_size(pos2(right + 6. * s, at.y - 9. * s), vec2(w, 18. * s));
        p.rect_filled(pr, 9. * s, fade(role.color(), 0.14));
        label(p, pr.center(), Align2::CENTER_CENTER, role.name(), 11. * s, role.color(), true);
        right = pr.right();
    }
    right
}

/// The approval card for messages to pane `to`, docked to the bottom of its terminal body.
/// `status` is the destination session's state, for the reason a delivery is held.
pub fn card(ui: &mut Ui, p: &Painter, body: Rect, z: f32, crew: &mut Crew, to: u64, status: Option<Status>) {
    let inbox = crew.relay.inbox(to);
    let Some(m) = inbox.first().map(|m| (*m).clone()) else {
        return;
    };
    let count = inbox.len();
    let ctx = ui.ctx().clone();
    let th = t();
    // Readable at any zoom: the card never shrinks below 75 % with the board.
    let s = z.clamp(0.75, 1.2);
    let pending = m.state == State::Pending;
    let editing = pending && crew.relay.draft.as_ref().is_some_and(|d| d.0 == m.id);
    let full = if editing {
        182.
    } else if pending {
        146.
    } else {
        58.
    } * s;
    let h = full.min(body.height() - 16. * s).max(10.);
    let a = if crew.freeze.is_some() {
        1.
    } else {
        motion::fade(&ctx, Id::new(("relay-card", m.id)), true, 0.2)
    };
    let shown = a >= 1.;
    let clip = p.clip_rect().intersect(body);
    if !clip.is_positive() {
        return;
    }
    if body.width() < 250. * s || body.height() < full + 20. * s {
        // Too small for the card: a notice that zooms the board to the pane to decide.
        let text = if pending { "Message needs approval" } else { "Message on its way" };
        let tint = if pending { th.warning } else { th.accent };
        let w = measure(&ctx, text, 11.5 * s, true) + 34. * s;
        let pill = Rect::from_center_size(pos2(body.center().x, body.bottom() - 22. * s), vec2(w, 24. * s));
        let id = Id::new(("relay-notice", to));
        let res = ui
            .interact(pill.intersect(clip), id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        ux::stop(ui, &res);
        let hover = motion::fade(&ctx, id.with("h"), res.hovered(), 0.11);
        let p = p.with_clip_rect(clip);
        p.rect(pill, 12. * s, mix(th.raised, th.hover, hover), Stroke::new(1.5 * s, tint), StrokeKind::Inside);
        if res.has_focus() {
            focus_ring(&p, pill, (12. * s) as u8, th.accent);
        }
        icon(&p, pill.left_center() + vec2(14. * s, 0.), if pending { "mail" } else { "send-horizontal" }, 12. * s, tint);
        label(&p, pill.left_center() + vec2(25. * s, 0.), Align2::LEFT_CENTER, text, 11.5 * s, th.ink, true);
        let tip = if pending { "Zoom to this pane to read and approve the message" } else { "Zoom to this pane to follow the delivery" };
        if res.on_hover_ui(|ui| tip_ui(ui, tip, "", "Enter")).clicked() {
            crew.zoom = Some(to);
        }
        return;
    }
    // The card slides up out of the bottom edge of the pane.
    let rect = Rect::from_min_size(
        pos2(body.left() + 12. * s, body.bottom() - 12. * s - h + (1. - a) * (h + 14. * s)),
        vec2(body.width() - 24. * s, h),
    );
    let rad = (12. * s).clamp(4., 20.) as u8;
    ui.scope(|ui| {
        ui.set_clip_rect(clip);
        // The card takes the pointer from the terminal underneath.
        ui.interact(rect, Id::new(("relay-card-bg", to)), Sense::click_and_drag());
        let p = ui.painter().clone();
        // A scrim fades the screen out above the card, so no half-covered line peeks out.
        let dark = th.terminal;
        let band = 22. * s * a;
        let under = Rect::from_min_max(pos2(body.left() + 1., rect.top() + 8. * s), body.right_bottom() - vec2(1., 1.));
        if under.is_positive() {
            let top = Rect::from_min_max(pos2(under.left(), under.top() - band), under.right_top());
            let mut mesh = epaint::Mesh::default();
            for (pos, alpha) in [(top.left_top(), 0.), (top.right_top(), 0.), (top.left_bottom(), a), (top.right_bottom(), a)] {
                mesh.colored_vertex(pos, fade(dark, alpha));
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 3, 2);
            p.add(mesh);
            p.rect_filled(under, CornerRadius { nw: 0, ne: 0, sw: 11, se: 11 }, fade(dark, a));
        }
        elevated(&p, rect, rad, th.raised, th.line_soft, 2);
        let x0 = rect.left() + 14. * s;
        let x1 = rect.right() - 14. * s;
        let w = x1 - x0;
        if !pending {
            held(ui, &p, rect, s, crew, &m, status);
            return;
        }
        // Who is talking to whom, and that it needs the user.
        let ry = rect.top() + 22. * s;
        let tight = w < 330. * s;
        let chip = if tight {
            // Narrow card: the names need the room; the amber dot and button carry the ask.
            String::new()
        } else if count > 1 {
            format!("1 of {count} · Needs approval")
        } else if m.paused {
            "Auto-approve paused · Needs approval".into()
        } else {
            "Needs approval".into()
        };
        let chip_w = if tight { 20. * s } else { measure(&ctx, &chip, 11. * s, true) + 26. * s };
        let chip_r = Rect::from_min_size(pos2(x1 - chip_w, ry - 10. * s), vec2(chip_w, 20. * s));
        let room = w - chip_w - 12. * s;
        let pills = room > 330. * s;
        let half = (room - 30. * s) / 2. - 26. * s;
        let mid = person(&p, pos2(x0, ry), &m.from, s, pills, half);
        icon(&p, pos2(mid + 15. * s, ry), "arrow-right", 14. * s, th.muted);
        person(&p, pos2(mid + 30. * s, ry), &m.to, s, pills, half);
        p.rect_filled(chip_r, 10. * s, th.warning_soft);
        if tight {
            p.circle_filled(chip_r.center(), 3.6 * s, th.warning);
            let why = if count > 1 { format!("Needs approval · 1 of {count}") } else { "Needs approval".into() };
            ui.interact(chip_r, Id::new(("relay-chip", m.id)), Sense::hover()).on_hover_text(why);
        } else {
            p.circle_filled(chip_r.left_center() + vec2(11. * s, 0.), 3.2 * s, th.warning);
            label(&p, chip_r.left_center() + vec2(19. * s, 0.), Align2::LEFT_CENTER, &chip, 11. * s, th.warning, true);
        }
        // The message itself.
        let box_h = if editing { 88. } else { 52. } * s;
        let mbox = Rect::from_min_size(pos2(x0, rect.top() + 40. * s), vec2(w, box_h));
        if editing {
            let mut draft = crew.relay.draft.take().map(|d| d.1).unwrap_or_default();
            let focus = ctx.memory(|mem| mem.has_focus(edit_id()));
            p.rect(
                mbox,
                (8. * s) as u8,
                th.sunken,
                Stroke::new(1.0_f32, if focus { th.accent } else { th.line }),
                StrokeKind::Inside,
            );
            let res = ui.put(
                mbox.shrink2(vec2(10. * s, 7. * s)),
                TextEdit::multiline(&mut draft)
                    .id(edit_id())
                    .frame(false)
                    .char_limit(MAX_TEXT)
                    .desired_rows(3)
                    .font(font(13. * s, false))
                    .text_color(th.ink),
            );
            let focused = res.has_focus();
            ctx.data_mut(|d| d.insert_temp(edit_id().with("focused"), focused));
            if !res.has_focus() && ctx.data(|d| d.get_temp::<u64>(edit_id())) != Some(m.id) {
                // Focus the draft once when editing starts.
                res.request_focus();
                ctx.data_mut(|d| d.insert_temp(edit_id(), m.id));
            }
            crew.relay.draft = Some((m.id, draft));
        } else {
            p.rect_filled(mbox, (8. * s) as u8, th.sunken);
            let mut job = LayoutJob::single_section(
                m.text.clone(),
                TextFormat { font_id: font(13. * s, false), color: th.ink, ..Default::default() },
            );
            job.wrap = TextWrapping {
                max_width: mbox.width() - 20. * s,
                max_rows: 2,
                break_anywhere: false,
                overflow_character: Some('…'),
            };
            let g = p.layout_job(job);
            let gy = mbox.center().y - g.size().y / 2.;
            p.galley(pos2(mbox.left() + 10. * s, gy), g, th.ink);
            let more = ui.interact(mbox, Id::new(("relay-text", m.id)), Sense::hover());
            if m.text.chars().count() > 90 {
                let full_text = m.text.clone();
                more.on_hover_ui(move |ui| {
                    ui.set_max_width(420.);
                    ui.label(RichText::new(full_text).size(13.));
                });
            }
        }
        // Auto-approve switch and the decision.
        let fy = rect.bottom() - 25. * s;
        let bh = 30. * s;
        let compact = w < 420. * s;
        let approve_w = 96. * s;
        let side_w = if compact { 34. } else if editing { 76. } else { 72. } * s;
        let mut x = x1 - approve_w;
        let approve = Btn::new("check", "Approve")
            .tone(Tone::Primary)
            .radius((9. * s) as u8)
            .sizes(14. * s, 13. * s)
            .tip(&format!("Type this message into {}", m.to.name))
            .id(("relay-approve", m.id))
            .show(ui, Rect::from_min_size(pos2(x, fy - bh / 2.), vec2(approve_w, bh)));
        x -= side_w + 6. * s;
        let second = Rect::from_min_size(pos2(x, fy - bh / 2.), vec2(side_w, bh));
        let (edit_clicked, cancel_edit) = if editing {
            let c = Btn::new("undo-2", if compact { "" } else { "Revert" })
                .tone(Tone::Ghost)
                .radius((9. * s) as u8)
                .sizes(14. * s, 13. * s)
                .tip("Back to the original text")
                .id(("relay-cancel-edit", m.id))
                .show(ui, second)
                .clicked();
            (false, c)
        } else {
            let e = Btn::new("pencil", if compact { "" } else { "Edit" })
                .tone(Tone::Soft)
                .radius((9. * s) as u8)
                .sizes(13. * s, 13. * s)
                .tip("Change the text before it is sent")
                .id(("relay-edit-btn", m.id))
                .show(ui, second)
                .clicked();
            (e, false)
        };
        x -= side_w + 6. * s;
        let decline = Btn::new("x", if compact { "" } else { "Decline" })
            .tone(Tone::Ghost)
            .radius((9. * s) as u8)
            .sizes(14. * s, 13. * s)
            .tip(&format!("Do not send · {} sees it was declined", m.from.name))
            .id(("relay-decline", m.id))
            .show(ui, Rect::from_min_size(pos2(x, fy - bh / 2.), vec2(side_w, bh)))
            .clicked();
        let g = crew.relay.grant(m.from.id, m.to.id);
        let sw_w = (x - 10. * s - x0).max(40. * s);
        let sw_label = if sw_w > 190. * s {
            "Auto-approve this link"
        } else if sw_w > 120. * s {
            "Auto-approve"
        } else if sw_w > 64. * s {
            "Auto"
        } else {
            ""
        };
        let sw = auto_switch(
            ui,
            Rect::from_min_size(pos2(x0, fy - 12. * s), vec2(sw_w.min(200. * s), 24. * s)),
            g.on,
            Id::new(("relay-auto", m.from.id, m.to.id)),
            s,
            sw_label,
        );
        let sw_clicked = sw.clicked();
        sw.on_hover_text(format!(
            "Approve the next {AUTO_TURNS} messages from {} to {} without asking, until Folio closes",
            m.from.name, m.to.name
        ));
        if sw_clicked {
            crew.relay.set_auto(m.from.id, m.to.id, !g.on);
        }
        if !shown {
            return;
        }
        if approve.clicked() {
            match crew.relay.approve(m.id) {
                Ok(()) => ctx.request_repaint(),
                Err(e) => crew.notice = e,
            }
        } else if edit_clicked {
            crew.relay.draft = Some((m.id, m.text.clone()));
            ctx.data_mut(|d| d.remove::<u64>(edit_id()));
        } else if cancel_edit {
            crew.relay.draft = None;
        } else if decline {
            crew.relay.decline(m.id);
            crew.notice = format!("Declined the message from {} to {}", m.from.name, m.to.name);
        }
    });
}

/// The slim card of an approved message waiting for the destination, or being typed.
fn held(ui: &mut Ui, p: &Painter, rect: Rect, s: f32, crew: &mut Crew, m: &Message, status: Option<Status>) {
    let th = t();
    let x0 = rect.left() + 14. * s;
    let cy = rect.center().y;
    provider_tile(p, pos2(x0 + 10. * s, cy), 20. * s, m.from.kind);
    icon(p, pos2(x0 + 30. * s, cy), "arrow-right", 12. * s, th.muted);
    provider_tile(p, pos2(x0 + 50. * s, cy), 20. * s, m.to.kind);
    let tx = x0 + 70. * s;
    let typing = matches!(m.state, State::Typed(_));
    let title = if typing {
        format!("Typing into {}…", m.to.name)
    } else if m.auto {
        let g = crew.relay.grant(m.from.id, m.to.id);
        let left = if g.on { AUTO_TURNS - g.used } else { 0 };
        format!("Auto-approved · {left} left")
    } else {
        "Approved".into()
    };
    let detail = if typing {
        "Enter follows when the echo settles".to_string()
    } else {
        match status {
            Some(Status::Working) => format!("Sends when {} is done", m.to.name),
            Some(Status::NeedsInput) => format!("Sends after you answer {}", m.to.name),
            Some(Status::Starting) => format!("Sends when {} has started", m.to.name),
            _ => format!("Sends when {} is ready", m.to.name),
        }
    };
    let buttons = if typing { 0. } else { 178. * s };
    let room = (rect.right() - 14. * s - buttons - tx).max(20.);
    label(p, pos2(tx, cy - 8. * s), Align2::LEFT_CENTER, &flow::fit(p, &title, font(13. * s, true), room), 13. * s, th.ink, true);
    label(p, pos2(tx, cy + 9. * s), Align2::LEFT_CENTER, &flow::fit(p, &detail, font(12. * s, false), room), 12. * s, th.muted, false);
    // The message itself on hover.
    let text_r = Rect::from_min_max(pos2(x0, rect.top()), pos2(tx + room, rect.bottom()));
    let (who, text) = (format!("{} → {}", m.from.label(), m.to.label()), m.text.clone());
    ui.interact(text_r, Id::new(("relay-held", m.id)), Sense::hover()).on_hover_ui(move |ui| {
        ui.set_max_width(420.);
        ui.label(RichText::new(who).strong().size(12.5));
        ui.label(RichText::new(text).size(13.));
    });
    if typing {
        return;
    }
    let bh = 30. * s;
    let mut x = rect.right() - 14. * s - 94. * s;
    let now = Btn::new("send-horizontal", "Send now")
        .tone(Tone::Soft)
        .radius((9. * s) as u8)
        .sizes(13. * s, 13. * s)
        .tip(&format!("Type it into {} now, even if it looks busy", m.to.name))
        .id(("relay-now", m.id))
        .show(ui, Rect::from_min_size(pos2(x, cy - bh / 2.), vec2(94. * s, bh)))
        .clicked();
    x -= 80. * s;
    let (icon_name, text, tip) = if m.auto {
        ("zap-off", "Stop", "Cancel this message and stop auto-approving this link")
    } else {
        ("x", "Cancel", "Do not send this message")
    };
    let cancel = Btn::new(icon_name, text)
        .tone(Tone::Ghost)
        .radius((9. * s) as u8)
        .sizes(13. * s, 13. * s)
        .tip(tip)
        .id(("relay-cancel", m.id))
        .show(ui, Rect::from_min_size(pos2(x, cy - bh / 2.), vec2(76. * s, bh)))
        .clicked();
    if now {
        crew.relay.send_now(m.id);
        ui.ctx().request_repaint();
    }
    if cancel {
        crew.relay.decline(m.id);
        if m.auto {
            crew.relay.set_auto(m.from.id, m.to.id, false);
        }
        crew.notice = format!("Cancelled the message from {} to {}", m.from.name, m.to.name);
    }
}

/// Marks links carrying messages: a solid amber mail badge while one waits for the user, an
/// outlined send badge once approved, each with a chevron toward the receiver, and a bolt
/// on directions with auto-approval on. With traffic both ways each badge sits nearer its
/// sender, so the two never cover each other.
pub fn link_badges(p: &Painter, crew: &Crew, rects: &HashMap<u64, Rect>, z: f32) {
    let th = t();
    let dot = z.max(0.7);
    // (from, to), stored link, open messages, any waiting for the user.
    let mut dirs: Vec<((u64, u64), (u64, u64), usize, bool)> = vec![];
    for m in crew.relay.queue.iter().filter(|m| m.state.open()) {
        let pending = m.state == State::Pending;
        match dirs.iter_mut().find(|d| d.0 == (m.from.id, m.to.id)) {
            Some(d) => {
                d.2 += 1;
                d.3 |= pending;
            }
            None => dirs.push(((m.from.id, m.to.id), m.link, 1, pending)),
        }
    }
    // Approved directions first, so the ones that need the user draw on top.
    dirs.sort_by_key(|d| d.3);
    let zaps: Vec<((u64, u64), (u64, u64))> = crew
        .relay
        .grants
        .iter()
        .filter(|(k, g)| g.on && !dirs.iter().any(|d| d.0 == **k))
        .filter_map(|(&k, _)| crew.relay.queue.iter().rev().find(|m| (m.from.id, m.to.id) == k).map(|m| (k, m.link)))
        .collect();
    let busy_back = |(from, to): (u64, u64)| dirs.iter().any(|d| d.0 == (to, from)) || zaps.iter().any(|z| z.0 == (to, from));
    // Point on the link at `u`, travelling from `from`.
    let path = |from: u64, (a, b): (u64, u64)| -> Option<Box<dyn Fn(f32) -> Pos2>> {
        let (&ra, &rb) = (rects.get(&a)?, rects.get(&b)?);
        Some(if a == from { Box::new(move |u| flow::curve(ra, rb, u)) } else { Box::new(move |u| flow::curve(rb, ra, u)) })
    };
    for &((from, to), link) in &zaps {
        let Some(along) = path(from, link) else { continue };
        let mid = along(if busy_back((from, to)) { 0.28 } else { 0.5 });
        let r = 11. * dot;
        p.circle(mid, r, th.raised, Stroke::new(1.5 * dot, th.accent));
        icon(p, mid, "zap", 12. * dot, th.accent);
    }
    for &((from, to), link, n, pending) in &dirs {
        let Some(along) = path(from, link) else { continue };
        let tint = if pending { th.warning } else { th.accent };
        // Retrace the link toward the receiver in the badge color.
        let pts: Vec<Pos2> = (0..=36).map(|i| along(i as f32 / 36.)).collect();
        p.add(Shape::line(pts, Stroke::new(2.5 * dot, fade(tint, 0.85))));
        let u = if busy_back((from, to)) { 0.28 } else { 0.5 };
        let mid = along(u);
        let dir = (along(u + 0.06) - along(u - 0.06)).normalized();
        let r = 16. * dot;
        p.add(shadow(1).as_shape(Rect::from_center_size(mid, vec2(2. * r, 2. * r)), r as u8));
        if pending {
            p.circle(mid, r, tint, Stroke::new(2. * dot, th.raised));
            icon(p, mid, "mail", 15. * dot, th.raised);
        } else {
            p.circle(mid, r, th.raised, Stroke::new(2. * dot, tint));
            icon(p, mid, "send-horizontal", 14. * dot, tint);
        }
        // A chevron just outside the badge shows which way the message travels.
        let tip = mid + dir * (r + 7. * dot);
        let side = dir.rot90() * 4.5 * dot;
        p.add(Shape::convex_polygon(
            vec![tip + dir * 4. * dot, tip - dir * 3. * dot + side, tip - dir * 3. * dot - side],
            tint,
            Stroke::NONE,
        ));
        if n > 1 {
            let c = mid + vec2(r * 0.75, -r * 0.75);
            p.circle(c, 7.5 * dot, th.ink, Stroke::new(1.5 * dot, th.raised));
            p.text(c, Align2::CENTER_CENTER, n.min(9).to_string(), font(9.5 * dot, true), th.raised);
        }
    }
}
impl App {
    /// A terminal as a message endpoint.
    fn peer(&self, id: u64) -> Peer {
        let (kind, name) = self
            .data
            .items
            .iter()
            .find(|o| o.id == id)
            .map(|o| (o.kind.min(3), o.name().to_string()))
            .unwrap_or((0, format!("Terminal {id}")));
        Peer { id, kind, name, role: self.crew.roles.get(&id).cloned() }
    }
    /// The `terminals` tool: linked agent terminals and the caller's outbox, or one linked
    /// terminal's visible screen.
    pub fn peers(&mut self, ctx: &Context, me: u64, args: &Value) -> Result<Value, String> {
        let list = linked(&self.data.items, &self.data.links, me);
        if let Some(v) = args.get("id") {
            let id = v.as_u64().ok_or("id must be a terminal id from the list")?;
            if !list.iter().any(|(o, _)| *o == id) {
                return Err(route(&self.data.items, &self.data.links, me, id)
                    .err()
                    .unwrap_or_else(|| format!("Terminal {id} is not reachable")));
            }
            let name = self.peer(id).name;
            let t = self
                .terms
                .get(&id)
                .filter(|t| !t.ended)
                .ok_or_else(|| format!("{name} is not running"))?;
            let mut screen = t.screen_text();
            if screen.len() > MAX_SCREEN {
                let mut cut = screen.len() - MAX_SCREEN;
                while !screen.is_char_boundary(cut) {
                    cut += 1;
                }
                screen = screen[cut..].to_string();
            }
            self.screen_read(ctx, me, id);
            return Ok(json!({"id": id, "name": name, "screen": screen}));
        }
        let mut rows = vec![];
        for (id, dir) in list {
            let Peer { name, kind, .. } = self.peer(id);
            let status = match self.terms.get_mut(&id) {
                Some(t) => crate::crew::status_style(Some(t.status())).0,
                None => "Not running".into(),
            };
            let role = self.crew.roles.get(&id).map(|r| r.name().to_string());
            rows.push(json!([id, name, crate::providers::LABELS[kind], role, status, dir]));
        }
        let now = ctx.input(|i| i.time);
        let outbox: Vec<Value> = self
            .crew
            .relay
            .queue
            .iter()
            .filter(|m| m.from.id == me)
            .rev()
            .take(6)
            .map(|m| json!([m.id, m.to.id, m.state.label(), (now - m.queued).max(0.).round() as u64]))
            .collect();
        Ok(json!({"you": me, "terminals": rows, "outbox": outbox}))
    }
    /// The `message` tool: queues a message for the user's approval.
    pub fn relay_submit(&mut self, ctx: &Context, me: u64, args: &Value) -> Result<Value, String> {
        let to = args.get("to").and_then(Value::as_u64).ok_or("to must be a terminal id from the terminals tool")?;
        let text = args.get("text").and_then(Value::as_str).ok_or("text must be a string")?;
        let link = route(&self.data.items, &self.data.links, me, to)?;
        let (from, dest) = (self.peer(me), self.peer(to));
        let now = ctx.input(|i| i.time);
        let id = self.crew.relay.submit(from, dest.clone(), link, text, now)?;
        ctx.request_repaint();
        let auto = self.crew.relay.find(id).is_some_and(|m| m.auto);
        Ok(json!({
            "message": id,
            "to": to,
            "state": if auto { "auto-approved" } else { "waiting for the user's approval" },
            "note": if auto {
                format!("Folio types it into {} when it is ready. This is not a reply; read their screen later with the terminals tool.", dest.name)
            } else {
                format!("The user approves, edits or declines it on the board before Folio types it into {}. This is not a reply; check the outbox or read their screen later with the terminals tool.", dest.name)
            }
        }))
    }
    /// Records and animates a screen read, coalescing repeated reads of the same screen.
    fn screen_read(&mut self, ctx: &Context, reader: u64, target: u64) {
        let now = ctx.input(|i| i.time);
        let Some(link) = [(target, reader), (reader, target)].into_iter().find(|l| self.data.links.contains(l)) else {
            return;
        };
        self.crew.flows.push(Flow {
            edges: vec![Edge { from: target, to: reader, link: Some(link), delay: 0. }],
            start: now,
            agent: reader,
            outgoing: false,
            color: Some(t().info),
        });
        let fresh = self
            .crew
            .relay
            .reads
            .get(&(reader, target))
            .is_none_or(|at| now - at > READ_COALESCE);
        self.crew.relay.reads.insert((reader, target), now);
        if fresh {
            let who = self.peer(target);
            self.crew.record(Handoff {
                agent: reader,
                outgoing: false,
                at: crate::crew::unix_now(),
                sources: vec![target],
                names: vec![who.label()],
                summary: format!("Read {}'s screen", who.name),
                task: String::new(),
                kind: flow::READ,
            });
        }
        ctx.request_repaint();
    }
    /// Types approved messages into their destinations and records deliveries.
    pub fn relay_tick(&mut self, ctx: &Context) {
        // Capture modes show messages but never type into a live session, and nothing is
        // typed while Folio is closing.
        if !self.crew.relay.in_flight() || !self.shot.is_empty() || self.crew.quitting.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let terms = &mut self.terms;
        let mut due: Option<std::time::Duration> = None;
        let steps = self.crew.relay.tick(now, |id| match terms.get_mut(&id) {
            Some(t) if !t.ended => {
                let status = t.status();
                if let Some(d) = t.status_due() {
                    due = Some(due.map_or(d, |v| v.min(d)));
                }
                Probe {
                    alive: !matches!(status, Status::Exited(_)),
                    status,
                    quiet: t.quiet().map_or(f64::MAX, |d| d.as_secs_f64()),
                }
            }
            _ => Probe::gone(),
        });
        for step in steps {
            match step {
                Step::Paste(id) => {
                    let Some(m) = self.crew.relay.find(id).cloned() else { continue };
                    // Only the destination pane's own live session: never another pane.
                    let sent = self
                        .terms
                        .get(&m.to.id)
                        .filter(|t| !t.ended)
                        .ok_or_else(|| format!("{} closed before the message was sent", m.to.name))
                        .and_then(|t| t.paste(&compose(&m, t.bracketed())).map(|()| t.serial));
                    match sent {
                        Ok(session) => self.crew.relay.typed_into(id, session),
                        Err(e) => self.crew.relay.fail(id, e),
                    }
                }
                Step::Enter(id) => {
                    let Some(m) = self.crew.relay.find(id).cloned() else { continue };
                    // Enter goes to the session that received the paste; a restarted or
                    // closed pane gets nothing.
                    match self.terms.get(&m.to.id).filter(|t| t.serial == m.session && !t.ended) {
                        Some(t) => match t.send(b"\r") {
                            Ok(()) => self.delivered(&m, now),
                            Err(e) => self.crew.relay.not_entered(id, e),
                        },
                        None => self.crew.relay.not_entered(id, format!("{} restarted or closed before Enter", m.to.name)),
                    }
                }
            }
        }
        if self.crew.relay.in_flight() {
            let typing = self.crew.relay.queue.iter().any(|m| matches!(m.state, State::Typed(_)));
            let wait = if typing {
                std::time::Duration::from_millis(90)
            } else {
                due.map_or(std::time::Duration::from_millis(900), |d| d + std::time::Duration::from_millis(30))
            };
            ctx.request_repaint_after(wait);
        }
    }
    /// A delivered message: handoffs on both agents and particles along the link.
    fn delivered(&mut self, m: &Message, now: f64) {
        let at = crate::crew::unix_now();
        let preview = library::short(&m.text.replace('\n', " "), 160);
        self.crew.record(Handoff {
            agent: m.to.id,
            outgoing: false,
            at,
            sources: vec![m.from.id],
            names: vec![m.from.label()],
            summary: format!("Message from {}", m.from.name),
            task: preview.clone(),
            kind: flow::MESSAGE,
        });
        self.crew.record(Handoff {
            agent: m.from.id,
            outgoing: true,
            at,
            sources: vec![m.to.id],
            names: vec![m.to.label()],
            summary: format!("Message to {}", m.to.name),
            task: preview,
            kind: flow::MESSAGE,
        });
        self.crew.flows.push(Flow {
            edges: vec![Edge { from: m.from.id, to: m.to.id, link: Some(m.link), delay: 0. }],
            start: now,
            agent: m.to.id,
            outgoing: false,
            color: Some(crate::crew::provider_color(m.from.kind)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board() -> (Vec<Item>, Vec<(u64, u64)>) {
        let items = vec![
            Item::new(1, NOTE, 0., 0., String::new()),
            Item::new(3, 0, 0., 0., String::new()),
            Item::new(4, 1, 0., 0., String::new()),
            Item::new(5, 2, 0., 0., String::new()),
            Item::new(6, 3, 0., 0., String::new()),
            Item::new(7, 1, 0., 0., String::new()),
        ];
        // Planner 3 → Builder 4 → Reviewer 5; a shell 6 linked to 3; 7 unlinked.
        (items, vec![(1, 3), (3, 4), (4, 5), (6, 3)])
    }
    fn peer(id: u64, kind: usize, name: &str) -> Peer {
        Peer { id, kind, name: name.into(), role: None }
    }
    fn idle() -> Probe {
        Probe { alive: true, status: Status::Idle, quiet: 5. }
    }
    #[test]
    fn routes_only_between_linked_agents() {
        let (items, links) = board();
        assert_eq!(route(&items, &links, 3, 4), Ok((3, 4)));
        assert_eq!(route(&items, &links, 4, 3), Ok((3, 4)), "replies travel the same link back");
        assert_eq!(route(&items, &links, 5, 4), Ok((4, 5)));
        for (from, to, why) in [
            (3, 5, "not linked"),
            (3, 7, "not linked"),
            (3, 6, "Shell"),
            (3, 1, "not an agent"),
            (3, 3, "is you"),
            (3, 99, "No item"),
            (6, 3, "Only agent"),
        ] {
            let e = route(&items, &links, from, to).unwrap_err();
            assert!(e.contains(why), "{from}->{to}: {e}");
        }
        let mut both = links.clone();
        both.push((4, 3));
        assert_eq!(route(&items, &both, 4, 3), Ok((4, 3)), "the link pointing the right way wins");
        assert_eq!(linked(&items, &both, 3), vec![(4, "both ways")]);
        assert_eq!(linked(&items, &links, 4), vec![(3, "them → you"), (5, "you → them")]);
        assert!(linked(&items, &links, 7).is_empty());
        // Text: control characters go, newlines stay, the length is bounded.
        assert_eq!(clean(" Build\u{1b}[31m it\nnow \u{7}").unwrap(), "Build[31m it\nnow");
        assert!(clean("  \n ").is_err());
        assert!(clean(&"x".repeat(MAX_TEXT)).is_ok());
        assert!(clean(&"é".repeat(MAX_TEXT + 1)).unwrap_err().contains("4001"));
    }
    #[test]
    fn approval_queue_state_machine() {
        let mut r = Relay::default();
        let (a, b) = (peer(3, 0, "Claude"), peer(4, 1, "Codex"));
        let id = r.submit(a.clone(), b.clone(), (3, 4), "Implement step 1", 10.).unwrap();
        assert_eq!(r.find(id).unwrap().state, State::Pending);
        // Nothing is typed before the user decides.
        assert!(r.tick(11., |_| idle()).is_empty());
        // Rate limit, then the waiting cap.
        assert!(r.submit(a.clone(), b.clone(), (3, 4), "again", 11.).unwrap_err().contains("Too fast"));
        r.submit(a.clone(), b.clone(), (3, 4), "two", 14.).unwrap();
        r.submit(a.clone(), b.clone(), (3, 4), "three", 18.).unwrap();
        assert!(r.submit(a.clone(), b.clone(), (3, 4), "four", 22.).unwrap_err().contains("still waiting"));
        assert_eq!(r.inbox(4).len(), 3);
        // Edit, then approve: the draft replaces the text.
        r.draft = Some((id, "Implement step 1 only".into()));
        r.approve(id).unwrap();
        let m = r.find(id).unwrap();
        assert!(m.edited && m.text == "Implement step 1 only" && m.state == State::Approved);
        assert!(r.approve(id).is_err(), "decided once");
        // Held while the destination works or asks the user a question.
        for status in [Status::Working, Status::NeedsInput, Status::Starting] {
            assert!(r.tick(23., |_| Probe { alive: true, status, quiet: 0. }).is_empty());
        }
        assert_eq!(r.tick(24., |_| idle()), vec![Step::Paste(id)]);
        assert_eq!(r.find(id).unwrap().state, State::Typed(24.));
        // Enter waits for the echo to settle, then the message is delivered.
        assert!(r.tick(24.2, |_| idle()).is_empty());
        assert!(r.tick(24.6, |_| Probe { alive: true, status: Status::Working, quiet: 0.1 }).is_empty());
        assert_eq!(r.tick(24.7, |_| idle()), vec![Step::Enter(id)]);
        assert_eq!(r.find(id).unwrap().state, State::Delivered);
        // Decline and cancel; a stopped destination fails the delivery.
        let two = r.inbox(4)[0].id;
        r.decline(two);
        assert_eq!(r.find(two).unwrap().state, State::Declined);
        let three = r.inbox(4)[0].id;
        r.approve(three).unwrap();
        assert!(r.tick(30., |_| Probe::gone()).is_empty());
        assert!(matches!(r.find(three).unwrap().state, State::Failed(_)));
        // Send now types into a busy destination.
        let four = r.submit(a.clone(), b.clone(), (3, 4), "four", 40.).unwrap();
        r.approve(four).unwrap();
        assert!(r.tick(41., |_| Probe { alive: true, status: Status::Working, quiet: 0. }).is_empty());
        r.send_now(four);
        assert_eq!(r.tick(42., |_| Probe { alive: true, status: Status::Working, quiet: 0. }), vec![Step::Paste(four)]);
        assert_eq!(r.tick(46.5, |_| Probe { alive: true, status: Status::Working, quiet: 0. }), vec![Step::Enter(four)], "Enter after 4 s at the latest");
        // One message at a time per destination.
        let (c, d) = (peer(5, 2, "Gemini"), peer(3, 0, "Claude"));
        let x = r.submit(c.clone(), b.clone(), (4, 5), "x", 50.).unwrap();
        let y = r.submit(d.clone(), b.clone(), (3, 4), "y", 50.).unwrap();
        r.approve(x).unwrap();
        r.approve(y).unwrap();
        assert_eq!(r.tick(51., |_| idle()), vec![Step::Paste(x)]);
        assert!(r.tick(51.1, |_| idle()).is_empty());
        // Closed endpoints and removed links fail open messages.
        r.revoke(|m| (m.id == y).then_some("Link removed"));
        assert_eq!(r.find(y).unwrap().state, State::Failed("Link removed".into()));
        // Composed text names the sender and how to reply; line breaks need bracketed paste.
        let mut m = r.find(id).unwrap().clone();
        m.from.role = Some(Role::Planner);
        let typed = compose(&m, true);
        assert!(typed.starts_with("[Folio] Message from Claude (Planner, terminal 3):\nImplement step 1 only\n"));
        assert!(typed.ends_with("to: 3]"));
        assert!(!compose(&m, false).contains('\n'));
    }
    #[test]
    fn auto_approve_is_bounded_per_link() {
        let mut r = Relay::default();
        let (a, b) = (peer(3, 0, "Claude"), peer(4, 1, "Codex"));
        r.set_auto(3, 4, true);
        let mut t = 0.;
        for turn in 0..AUTO_TURNS {
            t += 10.;
            let id = r.submit(a.clone(), b.clone(), (3, 4), "next", t).unwrap();
            let m = r.find(id).unwrap();
            assert!(m.auto && m.state == State::Approved, "turn {turn}");
            // Deliver so the waiting cap never applies.
            r.tick(t, |_| idle());
            r.tick(t + 1., |_| idle());
        }
        // The turn after the last one asks again and says why.
        let id = r.submit(a.clone(), b.clone(), (3, 4), "next", t + 10.).unwrap();
        let m = r.find(id).unwrap();
        assert!(!m.auto && m.paused && m.state == State::Pending);
        assert!(!r.grant(3, 4).on);
        // Grants are per direction.
        r.set_auto(3, 4, true);
        let back = r.submit(b.clone(), a.clone(), (3, 4), "reply", t + 20.).unwrap();
        assert_eq!(r.find(back).unwrap().state, State::Pending);
        // Finished messages are trimmed; open ones stay.
        let mut many = Relay::default();
        for i in 0..40 {
            let id = many.submit(peer(10 + i, 0, "A"), b.clone(), (10 + i, 4), "m", 0.).unwrap();
            if i > 0 {
                many.decline(id);
            }
        }
        assert_eq!(many.queue.len(), KEEP_DONE + 1);
        assert_eq!(many.queue[0].state, State::Pending);
    }
    #[test]
    fn approved_message_reaches_a_powershell_receiver() {
        // PowerShell stands in for both agents: Read-Host plays the receiving prompt and the
        // sender's MCP bridge is driven through its request files. No model is involved.
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.items.clear();
        app.data.links.clear();
        let folder = app.data.folder.clone();
        let shell = || Terminal::open(3, Path::new(&folder), ctx.clone(), false, "").unwrap();
        let mut sender = shell();
        // Canvas access stays off: messaging does not depend on it.
        sender.bridge = Some(crate::agent::Bridge::new(ctx.clone(), false, false).unwrap());
        let bridge = PathBuf::from(sender.bridge.as_ref().unwrap().paths(false).1).parent().unwrap().to_path_buf();
        app.terms.insert(10, sender);
        app.terms.insert(11, shell());
        app.data.items.push(Item::new(10, 0, 0., 0., folder.clone()));
        app.data.items.push(Item::new(11, 1, 600., 0., folder.clone()));
        app.data.items.push(Item::new(12, 2, 1200., 0., folder.clone()));
        app.data.items.push(Item::new(13, 3, 0., 600., folder.clone()));
        app.data.links.extend([(10, 11), (13, 10)]);
        app.crew.set_role(10, Some(Role::Planner));
        let start = std::time::Instant::now();
        let mut frame = |app: &mut App| {
            let input = RawInput { time: Some(start.elapsed().as_secs_f64()), ..Default::default() };
            let _ = ctx.run(input, |ctx| app.service(ctx));
            std::thread::sleep(std::time::Duration::from_millis(40));
        };
        let idle = |app: &mut App, frame: &mut dyn FnMut(&mut App)| {
            let t0 = std::time::Instant::now();
            while app.terms.get_mut(&11).unwrap().status() != Status::Idle {
                assert!(t0.elapsed().as_secs() < 30, "PowerShell did not settle");
                frame(app);
            }
        };
        idle(&mut app, &mut frame);
        app.terms[&11]
            .send(b"$s=Read-Host; if($s.Contains('(Planner, terminal 10)') -and $s.Contains('Ship the login form')){Write-Output (600+42)}\r")
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(900));
        // The sender's tools travel through its bridge folder like folio.mjs writes them.
        let call = |app: &mut App, frame: &mut dyn FnMut(&mut App), name: &str, args: Value| -> Value {
            let path = bridge.join(format!("{name}.in"));
            fs::write(&path, args.to_string()).unwrap();
            let out = path.with_extension("out");
            let t0 = std::time::Instant::now();
            while !out.exists() {
                assert!(t0.elapsed().as_secs() < 10, "no answer to {name}");
                frame(app);
            }
            let v = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
            fs::remove_file(out).unwrap();
            v
        };
        let list = call(&mut app, &mut frame, "a", json!({"tool": "terminals"}));
        assert_eq!(list["terminals"].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list["terminals"][0][0], 11);
        for (n, args, why) in [
            ("b", json!({"tool": "message", "to": 12, "text": "hi"}), "not linked"),
            ("c", json!({"tool": "message", "to": 13, "text": "hi"}), "Shell"),
            ("d", json!({"tool": "terminals", "id": 12}), "not linked"),
            ("e", json!({"tool": "canvas"}), "Canvas access off"),
        ] {
            let e = call(&mut app, &mut frame, n, args);
            assert!(e["error"].as_str().unwrap_or_default().contains(why), "{n}: {e}");
        }
        let queued = call(&mut app, &mut frame, "f", json!({"tool": "message", "to": 11, "text": "Ship the login form\nthen ping me"}));
        let id = queued["message"].as_u64().expect("queued");
        assert_eq!(queued["state"], "waiting for the user's approval");
        // Nothing reaches the receiver until the user approves.
        for _ in 0..30 {
            frame(&mut app);
        }
        assert_eq!(app.crew.relay.find(id).unwrap().state, State::Pending);
        assert!(!app.terms[&11].contains("642"));
        idle(&mut app, &mut frame);
        app.crew.relay.approve(id).unwrap();
        let t0 = std::time::Instant::now();
        while app.crew.relay.find(id).unwrap().state != State::Delivered {
            assert!(t0.elapsed().as_secs() < 15, "{:?}", app.crew.relay.find(id).unwrap().state);
            frame(&mut app);
        }
        let t0 = std::time::Instant::now();
        while !app.terms[&11].contains("642") {
            assert!(t0.elapsed().as_secs() < 10, "the receiver never read the message");
            frame(&mut app);
        }
        // Recorded on both agents and animated along the link.
        let kinds: Vec<_> = app.crew.handoffs.iter().map(|h| (h.agent, h.outgoing, h.kind)).collect();
        assert!(kinds.contains(&(11, false, flow::MESSAGE)) && kinds.contains(&(10, true, flow::MESSAGE)), "{kinds:?}");
        assert!(app.crew.flows.iter().any(|f| f.edges[0].from == 10 && f.edges[0].to == 11));
        // The sender reads the receiver's screen and sees its outbox.
        let screen = call(&mut app, &mut frame, "g", json!({"tool": "terminals", "id": 11}));
        assert!(screen["screen"].as_str().unwrap().contains("642"), "{screen}");
        assert!(app.crew.handoffs.iter().any(|h| h.agent == 10 && h.kind == flow::READ));
        let list = call(&mut app, &mut frame, "h", json!({"tool": "terminals"}));
        assert_eq!(list["outbox"][0][2], "delivered");
        // Removing the link revokes what is still open.
        let late = app.crew.relay.submit(app.peer(10), app.peer(11), (10, 11), "late", 1e6).unwrap();
        app.data.links.clear();
        frame(&mut app);
        assert_eq!(app.crew.relay.find(late).unwrap().state, State::Failed("the link was removed".into()));
        for t in app.terms.values_mut() {
            t.kill();
        }
    }
    #[test]
    fn closing_restarting_or_quitting_never_types_into_another_pane() {
        // PowerShell sessions stand in for the agents. A message caught mid-delivery must
        // never reach a different pane or a new session in the same pane.
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.items.clear();
        app.data.links.clear();
        let folder = app.data.folder.clone();
        let shell = || Terminal::open(3, Path::new(&folder), ctx.clone(), false, "").unwrap();
        for (id, kind, x) in [(20, 0, 0.), (21, 1, 600.), (22, 2, 1200.)] {
            app.terms.insert(id, shell());
            app.data.items.push(Item::new(id, kind, x, 0., folder.clone()));
        }
        app.data.links.extend([(20, 21), (20, 22)]);
        let start = std::time::Instant::now();
        let mut frame = |app: &mut App| {
            let input = RawInput { time: Some(start.elapsed().as_secs_f64()), ..Default::default() };
            let _ = ctx.run(input, |ctx| app.service(ctx));
            std::thread::sleep(std::time::Duration::from_millis(30));
        };
        let settle = |app: &mut App, frame: &mut dyn FnMut(&mut App)| {
            let t0 = std::time::Instant::now();
            while [20, 21, 22].iter().any(|id| app.terms.get_mut(id).is_some_and(|t| t.status() != Status::Idle)) {
                assert!(t0.elapsed().as_secs() < 30, "PowerShell did not settle");
                frame(app);
            }
        };
        let typed = |app: &mut App, frame: &mut dyn FnMut(&mut App), id: u64| {
            let t0 = std::time::Instant::now();
            while !matches!(app.crew.relay.find(id).unwrap().state, State::Typed(_)) {
                assert!(t0.elapsed().as_secs() < 15, "{:?}", app.crew.relay.find(id).unwrap().state);
                frame(app);
            }
        };
        let nowhere = |app: &App, marker: &str| {
            for (id, t) in &app.terms {
                assert!(!t.contains(marker), "{marker} reached pane {id}");
            }
        };
        settle(&mut app, &mut frame);
        // 1. The receiver closes between the paste and Enter.
        let a = app.crew.relay.submit(app.peer(20), app.peer(21), (20, 21), "CLOSEDMARK one", 100.).unwrap();
        app.crew.relay.approve(a).unwrap();
        typed(&mut app, &mut frame, a);
        app.terms.remove(&21);
        app.data.items.retain(|o| o.id != 21);
        app.data.links.retain(|l| l.0 != 21 && l.1 != 21);
        for _ in 0..40 {
            frame(&mut app);
        }
        assert!(matches!(app.crew.relay.find(a).unwrap().state, State::Failed(_)), "{:?}", app.crew.relay.find(a).unwrap().state);
        nowhere(&app, "CLOSEDMARK");
        // 2. The receiver restarts between the paste and Enter: the new session gets nothing.
        let b = app.crew.relay.submit(app.peer(20), app.peer(22), (20, 22), "RESTARTMARK two", 200.).unwrap();
        app.crew.relay.approve(b).unwrap();
        typed(&mut app, &mut frame, b);
        let old = app.terms.insert(22, shell()).unwrap();
        drop(old);
        for _ in 0..40 {
            frame(&mut app);
        }
        assert!(
            matches!(&app.crew.relay.find(b).unwrap().state, State::Failed(why) if why.contains("restarted")),
            "{:?}",
            app.crew.relay.find(b).unwrap().state
        );
        nowhere(&app, "RESTARTMARK");
        // 3. Quitting with one message pending and one approved: both are dropped untyped.
        settle(&mut app, &mut frame);
        let c = app.crew.relay.submit(app.peer(20), app.peer(22), (20, 22), "QUITMARK pending", 300.).unwrap();
        let d = app.crew.relay.submit(app.peer(20), app.peer(22), (20, 22), "QUITMARK approved", 400.).unwrap();
        app.crew.relay.approve(d).unwrap();
        app.end_sessions(start.elapsed().as_secs_f64());
        for _ in 0..30 {
            frame(&mut app);
        }
        for id in [c, d] {
            assert!(matches!(app.crew.relay.find(id).unwrap().state, State::Failed(_)), "{id}");
        }
        nowhere(&app, "QUITMARK");
        for t in app.terms.values_mut() {
            t.kill();
        }
    }
    #[test]
    fn escape_in_the_approval_editor_cancels_the_edit_only() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.items.clear();
        app.data.links.clear();
        app.data.library.hidden = true;
        let folder = app.data.folder.clone();
        app.data.items.push(Item::new(40, 0, -900., 0., folder.clone()));
        app.data.items.push(Item::new(41, 1, 300., 160., folder.clone()));
        app.data.links.push((40, 41));
        app.ed.selected = vec![41];
        let r = rr(0., 0., 1220., 770.);
        let id = app.crew.relay.submit(app.peer(40), app.peer(41), (40, 41), "Ship the login form", 1.).unwrap();
        app.crew.relay.draft = Some((id, "Ship the login form today".into()));
        for _ in 0..4 {
            crate::test_frame(&ctx, &mut app, r, vec![]);
            (app.pan, app.z) = (Vec2::ZERO, 1.);
        }
        assert!(ctx.memory(|m| m.has_focus(edit_id())), "the editor takes focus when editing starts");
        let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        crate::test_frame(&ctx, &mut app, r, vec![esc]);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        assert!(app.crew.relay.draft.is_none(), "Escape cancels the edit");
        let m = app.crew.relay.find(id).unwrap();
        assert_eq!((m.state.clone(), m.text.as_str()), (State::Pending, "Ship the login form"), "the card stays, unedited");
        assert_eq!(app.ed.selected, vec![41], "the board keeps its selection");
        assert!(app.dialog.is_none());
    }
}