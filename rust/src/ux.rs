//! App-wide UX layer: preferences, global shortcuts, overlays, toasts and dialog motion.
//!
//! `update()` calls [`App::ux_begin`] before drawing the board and [`App::ux_end`] after the
//! dialogs, so overlays can consume keys first and animate layers painted during the frame.
use super::*;
use eframe::egui::epaint::ClippedShape;
use toast::ToastKind;

/// Persisted look-and-feel settings (data/settings.json, separate from the board library).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Prefs {
    #[serde(default)]
    pub dark: bool,
    /// 0 follows Windows, 1 always reduces motion, 2 always animates.
    #[serde(default)]
    pub motion: u8,
    #[serde(default = "yes")]
    pub minimap: bool,
    /// Onboarding steps completed at least once: sketch or images, agent, link.
    #[serde(default)]
    pub steps: [bool; 3],
}
fn yes() -> bool {
    true
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            dark: false,
            motion: 0,
            minimap: true,
            steps: [false; 3],
        }
    }
}
impl Prefs {
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
}

/// Open/close motion for an overlay layer: scale and fade in while open, then replay the
/// last open frame while it fades out, so closing never needs the overlay's state.
#[derive(Default)]
pub struct Reveal {
    ghost: Vec<ClippedShape>,
}
impl Reveal {
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        ctx: &Context,
        id: &str,
        open: bool,
        origin: Pos2,
        layers: &[LayerId],
        from: f32,
        secs_in: f32,
        secs_out: f32,
    ) -> f32 {
        let k = motion::fade(ctx, Id::new(id), open, if open { secs_in } else { secs_out });
        if open {
            self.ghost = motion::snapshot(ctx, layers);
            if k < 1. {
                let tf = motion::pop(origin, motion::lerp(from, 1., k), vec2(0., (1. - k) * 6.));
                for &l in layers {
                    motion::fade_layer(ctx, l, k);
                    motion::transform_layer(ctx, l, tf);
                }
            }
        } else {
            // Anything painted this frame by an overlay that just closed is replaced by the ghost.
            for &l in layers {
                motion::fade_layer(ctx, l, 0.);
            }
            if k > 0. && !self.ghost.is_empty() {
                let tf = motion::pop(origin, motion::lerp(from + (1. - from) * 0.5, 1., k), vec2(0., (1. - k) * 4.));
                motion::paint_ghost(ctx, LayerId::new(Order::Foreground, Id::new((id, "ghost"))), &self.ghost, k, tf);
            } else {
                self.ghost.clear();
            }
        }
        k
    }
}

#[derive(Default)]
pub struct Ux {
    pub prefs: Prefs,
    /// Where prefs are saved; None in tests and capture modes.
    pub prefs_path: Option<PathBuf>,
    pub toasts: toast::Toasts,
    pub palette: palette::Palette,
    pub help: bool,
    pub settings: bool,
    pub settings_anchor: Option<Rect>,
    pub dialog_fx: Reveal,
    pub palette_fx: Reveal,
    pub help_fx: Reveal,
    pub settings_fx: Reveal,
    pub(crate) applied_dark: Option<bool>,
    pub system_reduced: Option<bool>,
    pub(crate) was_focused: bool,
    /// Scroll captured for overlays before the board sees it.
    pub scroll: Vec2,
    /// Capture at the minimum window size (`<mode> narrow`).
    pub narrow: bool,
    /// Capture in Night paper (`<mode> night`).
    pub night: bool,
    pub(crate) had_dialog: bool,
    /// Board pan and zoom held while an overlay is open (Ctrl+wheel must not move it).
    pub(crate) frozen: Option<(Vec2, f32)>,
}
impl Ux {
    pub fn save(&self) {
        if let Some(path) = &self.prefs_path {
            let tmp = path.with_extension("tmp");
            if fs::write(&tmp, serde_json::to_vec_pretty(&self.prefs).unwrap()).is_ok() {
                let _ = fs::rename(tmp, path);
            }
        }
    }
    /// An overlay that takes the keyboard and blocks the board is open.
    pub fn overlay_open(&self) -> bool {
        self.palette.open || self.help || self.settings
    }
    /// Resolved reduced-motion setting (Settings override, else Windows).
    pub fn reduced(&self) -> bool {
        match self.prefs.motion {
            1 => true,
            2 => false,
            _ => self.system_reduced.unwrap_or(false),
        }
    }
    /// File name for a capture of `mode`.
    pub fn shot_name(&self, mode: &str) -> String {
        let mut name = mode.to_string();
        if self.night && mode != "night" {
            name += "-night";
        }
        if self.narrow {
            name += "-narrow";
        }
        name
    }
}

impl App {
    /// Shows a toast. Prefer this over `self.notice` in new code.
    pub(crate) fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.ux.toasts.push(kind, text);
    }
    /// Applies the theme chosen in prefs to tokens, egui visuals and the grain texture.
    pub(crate) fn sync_theme(&mut self, ctx: &Context) {
        let dark = self.ux.prefs.dark;
        if self.ux.applied_dark != Some(dark) {
            set_theme(if dark { NIGHT } else { LIGHT });
            apply_visuals(ctx);
            self.texture = grain(ctx);
            self.ux.applied_dark = Some(dark);
            ctx.request_repaint();
        }
    }
    /// Start of frame: theme, reduced motion, capture staging and global shortcuts.
    pub(crate) fn ux_begin(&mut self, ctx: &Context, r: Rect) {
        self.sync_theme(ctx);
        let focused = ctx.input(|i| i.focused);
        if self.ux.system_reduced.is_none() || (focused && !self.ux.was_focused) {
            // Re-read the Windows setting whenever the window regains focus.
            self.ux.system_reduced = Some(cfg!(not(test)) && motion::system_reduced_motion());
        }
        self.ux.was_focused = focused;
        motion::set_reduced_motion(ctx, self.ux.reduced());
        self.stage_capture(r);
        self.ux_shortcuts(ctx);
        self.ux.scroll = Vec2::ZERO;
        let dialog = self.dialog.is_some();
        if dialog && !self.ux.had_dialog {
            // A sidebar or card field must not keep typing focus under a dialog.
            ctx.memory_mut(|m| m.stop_text_input());
        }
        self.ux.had_dialog = dialog;
        let overlay = self.ux.overlay_open() && !dialog;
        self.ux.frozen = overlay.then_some((self.pan, self.z));
        if overlay {
            // Overlays own the wheel; the board underneath stays where it is (see ux_end).
            self.ux.scroll = ctx.input(|i| i.smooth_scroll_delta);
            ctx.input_mut(|i| {
                i.smooth_scroll_delta = Vec2::ZERO;
                i.raw_scroll_delta = Vec2::ZERO;
            });
            if (self.ux.help || self.ux.settings) && ctx.wants_keyboard_input() {
                ctx.memory_mut(|m| m.stop_text_input());
            }
        }
        if overlay || dialog {
            // Covers the board and chrome so nothing under a dialog or overlay reacts, without
            // greying it out (the veil already dims it).
            Area::new(Id::new("ux-blocker"))
                .order(Order::Middle)
                .fixed_pos(r.min)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.allocate_rect(r, Sense::click_and_drag());
                });
        }
    }
    fn ux_shortcuts(&mut self, ctx: &Context) {
        if self.dialog.is_some() {
            return;
        }
        let terminal = self
            .focus
            .is_some_and(|id| self.terms.get(&id).is_some_and(|t| !t.ended));
        let palette_key = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::P))
            || (!terminal && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K)));
        if palette_key {
            if self.ux.palette.open {
                self.ux.palette.open = false;
            } else {
                self.open_palette("");
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)) {
            self.ux.help = !self.ux.help;
            self.ux.palette.open = false;
            self.ux.settings = false;
        }
        let typing = ctx.wants_keyboard_input();
        if !typing && !terminal && !self.ux.palette.open {
            let question = ctx.input_mut(|i| {
                let hit = i.events.iter().any(|e| matches!(e, Event::Text(t) if t == "?"));
                if hit {
                    i.events.retain(|e| !matches!(e, Event::Text(t) if t == "?"));
                }
                hit
            });
            if question {
                self.ux.help = !self.ux.help;
                self.ux.settings = false;
            }
        }
        if self.ux.overlay_open() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.ux.palette.open {
                self.ux.palette.open = false;
            } else if self.ux.help {
                self.ux.help = false;
            } else {
                self.ux.settings = false;
            }
        }
    }
    /// End of frame: dialog motion, overlays, notices to toasts, onboarding progress, toasts.
    pub(crate) fn ux_end(&mut self, ctx: &Context, r: Rect) {
        let was_dirty = self.dirty;
        if let Some((pan, z)) = self.ux.frozen.take() {
            self.pan = pan;
            self.z = z;
        }
        // Before the dialog snapshot, so closing dialogs fade out in the right colors.
        remap_legacy(ctx);
        let layers = [
            LayerId::new(Order::Middle, Id::new("shade")),
            LayerId::new(Order::Foreground, Id::new("dialog")),
            LayerId::new(Order::Foreground, Id::new("new-terminal")),
        ];
        let mut fx = std::mem::take(&mut self.ux.dialog_fx);
        fx.run(ctx, "dialog-fx", self.dialog.is_some(), r.center(), &layers, 0.96, 0.16, 0.12);
        self.ux.dialog_fx = fx;
        self.settings_ui(ctx, r);
        self.help_ui(ctx, r);
        self.palette_ui(ctx, r);
        self.absorb_notice();
        self.track_steps();
        let view = self.viewport(r);
        let dock = self.dock_rect(r);
        let lift = if self.mode_hint().is_some() { 46. } else { 0. };
        self.ux
            .toasts
            .show(ctx, pos2(view.center().x, dock.top() - 12. - lift));
        if self.dirty && !was_dirty {
            // A command run from an overlay changed the board: save on the next frame.
            ctx.request_repaint();
        }
    }
    /// Turns `self.notice` into a toast. Dialogs show their notice inline instead, and the
    /// link tool shows it in the mode chip.
    fn absorb_notice(&mut self) {
        if self.notice.is_empty() || self.dialog.is_some() || self.tool == 2 {
            return;
        }
        let text = std::mem::take(&mut self.notice);
        let kind = ToastKind::classify(&text);
        self.ux.toasts.push(kind, text);
    }
    fn track_steps(&mut self) {
        let s = self.ux.prefs.steps;
        if s.iter().all(|d| *d) {
            return;
        }
        let items = &self.data.items;
        let now = [
            s[0] || items.iter().any(|o| {
                o.kind == IMAGE || (o.kind == SKETCH && o.lines.iter().any(|l| !l.is_empty()))
            }),
            s[1] || items.iter().any(|o| o.kind < SKETCH),
            s[2] || !self.data.links.is_empty(),
        ];
        if now != s {
            self.ux.prefs.steps = now;
            self.ux.save();
        }
    }
    /// Scripted pointer for captures: `hover` rests on the Pen tool (dock hover state and
    /// tooltip), `tools` on the theme toggle while the Pen tool's mode chip shows.
    pub(crate) fn capture_input(&mut self, raw: &mut RawInput) {
        if self.frames < 30 {
            return;
        }
        let Some(r) = raw.screen_rect else { return };
        let at = match self.shot.as_str() {
            "hover" => self.dock_cell(r, "Pen").map(|c| c.center()),
            // The theme toggle in the top bar (see chrome::top_bar).
            "tools" => Some(rr(r.width() - 239., 11., 36., 36.).center()),
            _ => None,
        };
        if let Some(at) = at {
            raw.events.push(Event::PointerMoved(at));
        }
    }
    /// Scripted states for capture modes (see main()).
    fn stage_capture(&mut self, r: Rect) {
        if self.shot.is_empty() {
            return;
        }
        let f = self.frames;
        match (self.shot.as_str(), f) {
            ("night" | "palette" | "toasts", 3) => {
                // Zoom in a little so the board overflows and the minimap appears.
                self.zoom_to(self.z * 1.45);
                self.pan += vec2(-60., 30.);
            }
            ("night", 90) => self.toast(ToastKind::Success, "Linked 3 references to Claude"),
            ("palette", 40) => self.open_palette(""),
            ("palette", 60) => {
                self.ux.palette.query = "new".into();
                self.ux.palette.sel = 1;
            }
            ("help", 40) => self.ux.help = true,
            ("tools", 10) => self.tool = 1,
            ("settings", 40) => {
                self.ux.settings = true;
                self.ux.settings_anchor = Some(rr(r.width() - 199., 11., 36., 36.));
            }
            ("dialog", 40) => {
                self.lib.group = self.data.library.group.clone();
                self.lib.edit = "Checkout redesign".into();
                self.dialog = Some(Dialog::Create(false));
            }
            ("toasts", 60) => self.toast(ToastKind::Success, "Imported 3 images"),
            ("toasts", 75) => self.notice = "Sending linked context".into(),
            ("toasts", 90) => {
                self.notice = "Start this agent first. Links are saved.".into();
            }
            ("welcome", 1) => {
                self.data.items.clear();
                self.data.links.clear();
                self.ux.prefs.steps = [true, false, false];
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(k: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    #[test]
    fn palette_help_and_notice_toasts() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.library.hidden = true;
        let r = rr(0., 0., 1220., 770.);
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let notes = |a: &App| a.data.items.iter().filter(|o| o.kind == NOTE).count();
        let before = notes(&app);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        // Ctrl+K opens the palette, typing filters, Enter runs the best match.
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::K, ctrl)]);
        assert!(app.ux.palette.open);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, vec![Event::Text("new note".into())]);
        assert_eq!(app.ux.palette.query, "new note");
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!app.ux.palette.open, "running a command closes the palette");
        assert_eq!(notes(&app), before + 1, "New note ran through App::add");
        // Arrow keys move the selection; the theme command switches tokens and visuals.
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::K, ctrl)]);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, vec![Event::Text("night".into())]);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::ArrowDown, Modifiers::NONE), key(Key::ArrowUp, Modifiers::NONE)]);
        assert_eq!(app.ux.palette.sel, 0);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(app.ux.prefs.dark && t().dark && ctx.style().visuals.dark_mode);
        // Esc closes an open palette without touching the board.
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::K, ctrl)]);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!app.ux.palette.open);
        // F1 and ? toggle the shortcut sheet; Esc closes it.
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::F1, Modifiers::NONE)]);
        assert!(app.ux.help);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!app.ux.help);
        crate::test_frame(&ctx, &mut app, r, vec![Event::Text("?".into())]);
        assert!(app.ux.help);
        crate::test_frame(&ctx, &mut app, r, vec![Event::Text("?".into())]);
        assert!(!app.ux.help);
        // Legacy notices become classified toasts.
        app.notice = "Save failed: disk full".into();
        crate::test_frame(&ctx, &mut app, r, vec![]);
        assert!(app.notice.is_empty());
        let last = app.ux.toasts.list.last().unwrap();
        assert_eq!(last.kind, ToastKind::Error);
        // While a dialog is open the notice stays inline instead.
        app.dialog = Some(Dialog::Quit);
        app.notice = "Busy".into();
        crate::test_frame(&ctx, &mut app, r, vec![]);
        assert_eq!(app.notice, "Busy");
        set_theme(LIGHT);
    }
    #[test]
    fn reveal_fades_in_then_replays_a_fading_ghost() {
        let ctx = Context::default();
        let layer = LayerId::new(Order::Foreground, Id::new("probe"));
        let ghost = LayerId::new(Order::Foreground, Id::new(("probe-fx", "ghost")));
        let mut fx = Reveal::default();
        let mut alpha = vec![];
        // 5 frames closed, 15 open, 15 closed; test frames advance 1/60 s.
        for f in 0..35 {
            let open = (5..20).contains(&f);
            let _ = ctx.run(RawInput::default(), |ctx| {
                if open {
                    ctx.layer_painter(layer).rect_filled(rr(0., 0., 10., 10.), 0, Color32::RED);
                }
                fx.run(ctx, "probe-fx", open, pos2(5., 5.), &[layer], 0.96, 0.16, 0.12);
                let a = ctx.graphics(|g| {
                    [layer, ghost]
                        .iter()
                        .filter_map(|l| g.get(*l))
                        .flat_map(|l| l.all_entries())
                        .filter_map(|cs| match &cs.shape {
                            Shape::Rect(r) => Some(r.fill.a()),
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0)
                });
                alpha.push(a);
            });
        }
        assert_eq!(alpha[4], 0);
        assert!(alpha[5] < 128, "opening starts transparent: {alpha:?}");
        assert!(alpha[6] > alpha[5]);
        assert_eq!(alpha[19], 255, "fully shown while open");
        assert!(alpha[20] > 0 && alpha[20] < 255, "closing replays a fading ghost: {alpha:?}");
        assert_eq!(alpha[34], 0, "ghost is gone after the exit motion");
        // Reduced motion: open and close are instant.
        motion::set_reduced_motion(&ctx, true);
        let mut seen = vec![];
        for open in [true, false] {
            let _ = ctx.run(RawInput::default(), |ctx| {
                motion::set_reduced_motion(ctx, true);
                if open {
                    ctx.layer_painter(layer).rect_filled(rr(0., 0., 10., 10.), 0, Color32::RED);
                }
                seen.push(fx.run(ctx, "probe-fx", open, pos2(5., 5.), &[layer], 0.96, 0.16, 0.12));
            });
        }
        assert_eq!(seen, vec![1., 0.]);
    }
    #[test]
    fn prefs_roundtrip_with_defaults() {
        let old: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Prefs::default());
        assert!(old.minimap);
        let p = Prefs {
            dark: true,
            motion: 1,
            minimap: false,
            steps: [true, false, true],
        };
        let back: Prefs = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        let ux = Ux {
            prefs: p,
            ..Default::default()
        };
        assert!(ux.reduced());
    }
}
