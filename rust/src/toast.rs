//! Toast stack: short feedback above the dock.
//!
//! Toasts auto-dismiss with a progress line, pause while the pointer rests on the stack and
//! close on click. `self.notice = ...` still works: the app turns new notices into toasts.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}
impl ToastKind {
    /// Guesses the kind of a free-form notice string.
    pub fn classify(text: &str) -> Self {
        let s = text.to_lowercase();
        const ERROR: [&str; 22] = [
            "fail", "error", "unavailable", "could not", "couldn't", "cannot", "can't", "invalid",
            "missing", "denied", "not found", "no ", "busy", "too large", "unsupported", "first",
            "already", "outside", "choose a", "enter a", "unknown", "use an",
        ];
        const SUCCESS: [&str; 11] = [
            "saved", "added", "imported", "sent ", "sent.", "made", "created", "copied", "removed",
            "restored", "access on",
        ];
        if ERROR.iter().any(|w| s.contains(w)) {
            ToastKind::Error
        } else if SUCCESS.iter().any(|w| s.contains(w)) || s.starts_with("sent") || s.starts_with("linked") {
            ToastKind::Success
        } else {
            ToastKind::Info
        }
    }
    fn icon(self) -> &'static str {
        match self {
            ToastKind::Info => "info",
            ToastKind::Success => "circle-check",
            ToastKind::Error => "circle-alert",
        }
    }
    fn colors(self, th: &theme::Theme) -> (Color32, Color32) {
        match self {
            ToastKind::Info => (th.info, th.info_soft),
            ToastKind::Success => (th.success, th.success_soft),
            ToastKind::Error => (th.danger, th.danger_soft),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub text: String,
    /// How many identical notices were merged into this toast.
    pub count: u32,
    /// Visible, unpaused seconds so far.
    pub shown: f64,
    /// Seconds before it starts leaving.
    pub life: f64,
    /// When the first frame showed it.
    pub born: Option<f64>,
    /// When the exit animation started.
    pub leaving: Option<f64>,
    last: Option<f64>,
}

/// Seconds a toast stays, longer for errors and long text.
pub fn duration(kind: ToastKind, text: &str) -> f64 {
    let base = match kind {
        ToastKind::Error => 6.0,
        ToastKind::Success => 3.2,
        ToastKind::Info => 3.6,
    };
    base + (text.chars().count() as f64 / 40.).min(3.)
}
pub const ENTER: f64 = 0.18;
pub const EXIT: f64 = 0.16;
pub const MAX: usize = 4;

#[derive(Default)]
pub struct Toasts {
    pub list: Vec<Toast>,
    next: u64,
    hovered: bool,
}
impl Toasts {
    /// Adds a toast, or refreshes an identical one that is still visible.
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) -> u64 {
        let text: String = text.into().trim().to_string();
        if text.is_empty() {
            return 0;
        }
        if let Some(t) = self
            .list
            .iter_mut()
            .find(|t| t.leaving.is_none() && t.text == text)
        {
            // A notice re-set every frame (for example a failing save) only refreshes the toast;
            // a repeat after it has been on screen for a moment counts.
            if t.shown >= 0.5 {
                t.count += 1;
            }
            t.shown = 0.;
            t.kind = kind;
            return t.id;
        }
        self.next += 1;
        self.list.push(Toast {
            id: self.next,
            kind,
            life: duration(kind, &text),
            text,
            count: 1,
            shown: 0.,
            born: None,
            leaving: None,
            last: None,
        });
        // Keep the stack short: the oldest live toasts leave first.
        let live: Vec<u64> = self.live().map(|t| t.id).collect();
        for id in live.iter().take(live.len().saturating_sub(MAX)) {
            if let Some(t) = self.list.iter_mut().find(|t| t.id == *id) {
                t.shown = t.life;
            }
        }
        self.next
    }
    pub fn live(&self) -> impl Iterator<Item = &Toast> {
        self.list.iter().filter(|t| t.leaving.is_none())
    }
    /// Advances timers. While `paused` (pointer on the stack) nothing expires.
    pub fn tick(&mut self, now: f64, paused: bool) {
        for t in &mut self.list {
            let dt = t.last.map_or(0., |l| (now - l).max(0.));
            t.last = Some(now);
            t.born.get_or_insert(now);
            if t.leaving.is_none() {
                if !paused {
                    t.shown += dt;
                }
                if t.shown >= t.life {
                    t.leaving = Some(now);
                }
            }
        }
        self.list
            .retain(|t| t.leaving.is_none_or(|s| now - s < EXIT));
    }
    pub fn dismiss(&mut self, id: u64, now: f64) {
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            t.leaving.get_or_insert(now);
        }
    }
    /// Seconds until the next toast needs a frame (expiry), if any.
    fn next_event(&self) -> Option<f64> {
        self.live()
            .map(|t| (t.life - t.shown).max(0.))
            .reduce(f64::min)
    }
    /// Paints the stack so its bottom edge sits at `anchor`, centered horizontally but kept
    /// inside `lane` (so it never covers the minimap).
    pub fn show(&mut self, ctx: &Context, anchor: Pos2, lane: Rect) {
        let now = ctx.input(|i| i.time);
        self.tick(now, self.hovered);
        if self.list.is_empty() {
            self.hovered = false;
            return;
        }
        let th = t();
        let reduced = motion::reduced_motion(ctx);
        let pointer = ctx.pointer_hover_pos();
        let mut hovered = false;
        let mut dismiss = None;
        let mut y = anchor.y;
        let mut busy = false;
        let wrap = 340.;
        let natural = |toast: &Toast| {
            let galley = ctx.fonts(|f| f.layout(toast.text.clone(), font(13.5, false), th.ink, wrap));
            let extra = if toast.count > 1 { 30. } else { 0. };
            ((galley.size().x + 44. + 40. + extra).clamp(250., 470.), galley)
        };
        // One width for the whole stack, so the cards line up; it glides as toasts come and go.
        let widest = self.list.iter().filter(|t| t.leaving.is_none()).map(|t| natural(t).0).fold(250., f32::max);
        let w = motion::glide(ctx, Id::new("toast-stack-w"), widest, 0.18);
        let cx = if lane.width() >= w { anchor.x.clamp(lane.left() + w / 2., lane.right() - w / 2.) } else { lane.center().x };
        let anchor = pos2(cx, anchor.y);
        for toast in self.list.iter().rev() {
            let (_, galley) = natural(toast);
            let h = (galley.size().y + 24.).max(46.);
            let age = now - toast.born.unwrap_or(now);
            let enter = if reduced { 1. } else { motion::ease_out_cubic((age / ENTER) as f32) };
            let exit = match toast.leaving {
                Some(s) if !reduced => 1. - motion::ease_in_cubic(((now - s) / EXIT) as f32),
                Some(_) => 0.,
                None => 1.,
            };
            busy |= enter < 1. || toast.leaving.is_some();
            let alpha = (enter * exit).clamp(0., 1.);
            // Stack positions glide when a neighbour leaves.
            let target = y - h;
            let top = motion::glide(ctx, Id::new(("toast-y", toast.id)), target, 0.18);
            let slide = (1. - enter) * 14. + (1. - exit) * 8.;
            let rect = Rect::from_min_size(pos2(anchor.x - w / 2., top + slide), vec2(w, h));
            if toast.leaving.is_none() {
                y = target - 8.;
            }
            let id = toast.id;
            let area = Area::new(Id::new(("toast", id)))
                .order(Order::Tooltip)
                .fixed_pos(rect.min)
                .constrain(false)
                .interactable(toast.leaving.is_none())
                .show(ctx, |ui| {
                    ui.set_opacity(alpha);
                    let (r, res) = ui.allocate_exact_size(rect.size(), Sense::click());
                    let res = res.on_hover_cursor(CursorIcon::PointingHand);
                    let (col, soft) = toast.kind.colors(&th);
                    let p = ui.painter();
                    let over = motion::fade(ui.ctx(), Id::new(("toast-h", id)), res.hovered(), 0.1);
                    elevated(p, r, 12, mix(th.raised, th.surface, over * 0.6), th.line, 3);
                    let badge = pos2(r.left() + 24., r.center().y);
                    p.circle_filled(badge, 13., soft);
                    icon(p, badge, toast.kind.icon(), 15., col);
                    let text_pos = pos2(r.left() + 46., r.center().y - galley.size().y / 2.);
                    p.galley(text_pos, galley.clone(), th.ink);
                    if toast.count > 1 {
                        label(
                            p,
                            pos2(text_pos.x + galley.size().x + 8., r.center().y),
                            Align2::LEFT_CENTER,
                            &format!("×{}", toast.count),
                            12.,
                            th.muted,
                            true,
                        );
                    }
                    // Click anywhere to dismiss; the x appears on hover as a hint.
                    icon(p, pos2(r.right() - 20., r.center().y), "x", 14., fade(th.muted, over));
                    if !reduced && toast.leaving.is_none() {
                        let k = (1. - toast.shown / toast.life).clamp(0., 1.) as f32;
                        let bar = Rect::from_min_size(
                            pos2(r.left() + 12., r.bottom() - 4.),
                            vec2((r.width() - 24.) * k, 2.),
                        );
                        p.rect_filled(bar, 1, fade(col, 0.45));
                    }
                    res.clicked()
                });
            if area.inner {
                dismiss = Some(id);
            }
            if pointer.is_some_and(|p| rect.contains(p)) && toast.leaving.is_none() {
                hovered = true;
            }
        }
        self.hovered = hovered;
        if let Some(id) = dismiss {
            self.dismiss(id, now);
            busy = true;
        }
        if busy || (!reduced && !hovered) {
            // The progress line moves every frame while a toast is visible.
            ctx.request_repaint();
        } else if let Some(s) = self.next_event() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(s.max(0.016)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classify_notices() {
        assert_eq!(ToastKind::classify("Save failed: disk full"), ToastKind::Error);
        assert_eq!(ToastKind::classify("Copy a screenshot first"), ToastKind::Error);
        assert_eq!(ToastKind::classify("Screenshot added"), ToastKind::Success);
        assert_eq!(ToastKind::classify("Imported 3 images"), ToastKind::Success);
        assert_eq!(ToastKind::classify("Sent to the terminal. Check the agent response."), ToastKind::Success);
        assert_eq!(ToastKind::classify("Sending linked context"), ToastKind::Info);
        assert_eq!(ToastKind::classify("Canvas access paused"), ToastKind::Info);
    }
    #[test]
    fn lifecycle_pause_merge_dismiss() {
        let mut s = Toasts::default();
        let a = s.push(ToastKind::Success, "Saved");
        assert_eq!(s.push(ToastKind::Success, "  "), 0, "blank notices are ignored");
        s.tick(0., false);
        s.tick(1., false);
        assert_eq!(s.list[0].shown, 1.);
        // Hovering pauses the clock.
        s.tick(5., true);
        assert_eq!(s.list[0].shown, 1.);
        // The same text merges and restarts its timer.
        assert_eq!(s.push(ToastKind::Success, "Saved"), a);
        assert_eq!(s.list[0].count, 2);
        assert_eq!(s.list[0].shown, 0.);
        s.push(ToastKind::Success, "Saved");
        assert_eq!(s.list[0].count, 2, "an immediate repeat refreshes without counting");
        let life = s.list[0].life;
        s.tick(5. + life + 0.01, false);
        assert!(s.list[0].leaving.is_some(), "expired toasts start leaving");
        s.tick(5. + life + EXIT + 0.02, false);
        assert!(s.list.is_empty(), "and are removed after the exit animation");
        // Click to dismiss.
        let b = s.push(ToastKind::Error, "Could not open");
        s.tick(10., false);
        s.dismiss(b, 10.5);
        s.tick(10.5 + EXIT + 0.01, false);
        assert!(s.list.is_empty());
        // At most MAX live toasts.
        for i in 0..7 {
            s.push(ToastKind::Info, format!("Note {i}"));
        }
        s.tick(20., false);
        assert_eq!(s.live().count(), MAX);
    }
}
