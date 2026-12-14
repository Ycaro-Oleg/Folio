//! App-wide UX layer: preferences, global shortcuts, keyboard focus, overlays, toasts and
//! dialog motion.
//!
//! `update()` calls [`App::ux_begin`] before drawing the board and [`App::ux_end`] after the
//! dialogs, so overlays can consume keys first and animate layers painted during the frame.
//!
//! Keyboard focus: controls register themselves as focus stops ([`stop`]) inside the current
//! [`Zone`]. Folio owns Tab and Shift+Tab (egui's own traversal would also land on the paper,
//! cards and other invisible targets): [`App::input_hook`] takes Tab out of the raw input and
//! [`App::ux_end`] moves focus through the stops in zone order (top bar, library, view,
//! dock, board), trapped inside the topmost dialog, popover or menu. Arrow keys move between
//! the stops of one zone while a control has focus. Escape closes only the topmost layer
//! ([`App::escape_layer`]).
use super::*;
use eframe::egui::epaint::ClippedShape;
use toast::ToastKind;

/// Interface scale steps offered in Settings and by Ctrl+= and Ctrl+-.
pub const SCALES: [f32; 4] = [0.9, 1.0, 1.1, 1.25];
/// The layout floor in points: the minimum window size at 100%.
pub const MIN_POINTS: Vec2 = vec2(820., 580.);
/// The release whose "What's new" card the user has dismissed (see `Prefs::seen`).
pub const RELEASE: &str = "2.0";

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
    /// Onboarding steps completed at least once: draw, agent, link.
    #[serde(default)]
    pub steps: [bool; 3],
    /// Interface scale (one of [`SCALES`]); the whole UI, board included, grows or shrinks.
    #[serde(default = "one")]
    pub scale: f32,
    /// Last release whose "What's new" card was shown and dismissed ("" before 2.0).
    #[serde(default)]
    pub seen: String,
}
fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            dark: false,
            motion: 0,
            minimap: true,
            steps: [false; 3],
            scale: 1.,
            seen: String::new(),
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
    /// The saved scale snapped to the nearest offered step.
    pub fn scale_step(&self) -> usize {
        SCALES
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - self.scale).abs().total_cmp(&(b.1 - self.scale).abs()))
            .map_or(1, |(i, _)| i)
    }
}

/// Keyboard focus zones in Tab order. Overlay zones (popover, settings, help, dialog) trap
/// focus while their layer is open.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub enum Zone {
    TopBar,
    Sidebar,
    /// Controls floating over the board: zoom, welcome and "What's new" cards.
    View,
    Dock,
    /// Controls on cards and panes.
    #[default]
    Board,
    /// A context menu (library row menus).
    Popover,
    Settings,
    Help,
    Dialog,
}
/// One keyboard focus stop registered this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub zone: Zone,
    pub id: Id,
    pub rect: Rect,
    /// Text fields keep the arrow keys for their cursor.
    pub text: bool,
}
#[derive(Clone, Default)]
struct Stops {
    zone: Zone,
    list: Vec<Stop>,
}
/// A focus move requested from the keyboard.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Nav {
    /// Tab (false) or Shift+Tab (true): through every zone of the active layer.
    Tab(bool),
    /// Arrow keys: previous (true) or next within the focused stop's zone.
    Arrow(bool),
}
fn stops_id() -> Id {
    Id::new("folio-focus-stops")
}
/// Controls registered after this call belong to zone `z` (until the next call).
pub fn zone(ctx: &Context, z: Zone) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Stops>(stops_id()).zone = z);
}
/// Registers a clickable control as a keyboard focus stop in the current zone.
pub fn stop(ui: &Ui, res: &Response) {
    register(ui, res, false)
}
/// Registers a text field as a focus stop (it keeps the arrow keys).
pub fn text_stop(ui: &Ui, res: &Response) {
    register(ui, res, true)
}
fn register(ui: &Ui, res: &Response, text: bool) {
    if !res.enabled() || !res.sense.is_focusable() {
        return;
    }
    ui.ctx().data_mut(|d| {
        let s = d.get_temp_mut_or_default::<Stops>(stops_id());
        let zone = s.zone;
        s.list.push(Stop { zone, id: res.id, rect: res.rect, text });
    });
    if res.gained_focus() {
        // Tabbing into a scrolled list brings the row into view.
        ui.scroll_to_rect(res.rect, None);
    }
}
/// Sorts stops in reading order: rows top to bottom (centers within 12 points share a row),
/// then left to right. Zones keep the order given by `zones`.
pub fn reading_order(stops: &mut Vec<Stop>, zones: &[Zone]) {
    stops.retain(|s| zones.contains(&s.zone));
    let rank = |z: Zone| zones.iter().position(|x| *x == z).unwrap_or(usize::MAX);
    stops.sort_by(|a, b| {
        rank(a.zone)
            .cmp(&rank(b.zone))
            .then(a.rect.center().y.total_cmp(&b.rect.center().y))
    });
    // Group into rows, then order each row by x.
    let mut out: Vec<Stop> = Vec::with_capacity(stops.len());
    let mut i = 0;
    while i < stops.len() {
        let mut j = i + 1;
        while j < stops.len()
            && stops[j].zone == stops[i].zone
            && (stops[j].rect.center().y - stops[j - 1].rect.center().y).abs() < 12.
        {
            j += 1;
        }
        let mut row = stops[i..j].to_vec();
        row.sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
        out.extend(row);
        i = j;
    }
    // A control drawn twice in a frame (a ghost) keeps its first place.
    let mut seen = std::collections::HashSet::new();
    out.retain(|s| seen.insert(s.id));
    *stops = out;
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
    pub(crate) had_overlay: bool,
    /// Board pan and zoom held while an overlay is open (Ctrl+wheel must not move it).
    pub(crate) frozen: Option<(Vec2, f32)>,
    /// Focus stops registered last frame, and the one that had keyboard focus.
    pub(crate) stops: Vec<Stop>,
    pub(crate) focus_stop: Option<Stop>,
    /// The layer Tab currently moves through (its first zone), the control that opened it from
    /// the keyboard, and whether its first control still has to take focus.
    pub(crate) layer: Zone,
    pub(crate) opener: Option<Id>,
    pub(crate) autofocus: bool,
    /// Focus moves taken from the keyboard this frame (see `input_hook`).
    pub nav: Vec<Nav>,
    /// A text field had keyboard focus at the end of last frame.
    pub(crate) typing_last: bool,
    /// This frame's Escape went to a layer: the board and `update()` must not act on it.
    pub esc_taken: bool,
    /// The "What's new in 2.0" card is showing.
    pub whats_new: bool,
    /// Interface scale in effect (the saved one, limited so the layout keeps its floor).
    pub scale_now: f32,
    /// Where the minimap was drawn this frame, if it is showing.
    pub minimap_at: Option<Rect>,
    pub(crate) ready: bool,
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
        // main() appends "-narrow" to the mode itself; name it once, after "-night".
        let base = if self.narrow { mode.strip_suffix("-narrow").unwrap_or(mode) } else { mode };
        let mut name = base.to_string();
        if self.night && base != "night" {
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
    /// A live terminal has the keyboard (no dialog or overlay above it).
    fn terminal_keys(&self) -> bool {
        self.dialog.is_none()
            && !self.ux.overlay_open()
            && self.focus.is_some_and(|id| self.terms.get(&id).is_some_and(|t| !t.ended))
    }
    /// Raw input before egui sees it: scripted capture pointers, and Folio's own Tab and arrow
    /// focus moves (see the module docs). A focused terminal keeps Tab.
    pub(crate) fn input_hook(&mut self, raw: &mut RawInput) {
        self.capture_input(raw);
        if !self.shot.is_empty() {
            // Captures run beside other windows: render focus as if the window had it.
            raw.focused = true;
        }
        let zones = self.focus_zones();
        // A layer that registers no stops of its own keeps egui's native Tab order.
        let owned = self.ux.stops.iter().any(|s| zones.contains(&s.zone));
        if self.terminal_keys() || !owned {
            return;
        }
        let roving = self.ux.focus_stop.is_some_and(|s| !s.text);
        let mut nav = vec![];
        raw.events.retain(|e| match e {
            Event::Key { key: Key::Tab, pressed, modifiers, .. } if !modifiers.ctrl && !modifiers.alt => {
                if *pressed {
                    nav.push(Nav::Tab(modifiers.shift));
                }
                false
            }
            Event::Key { key, pressed, modifiers, .. }
                if roving
                    && modifiers.is_none()
                    && matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown) =>
            {
                if *pressed {
                    nav.push(Nav::Arrow(matches!(key, Key::ArrowLeft | Key::ArrowUp)));
                }
                false
            }
            _ => true,
        });
        self.ux.nav.extend(nav);
    }
    /// Start of frame: theme, scale, reduced motion, capture staging, Escape and global shortcuts.
    pub(crate) fn ux_begin(&mut self, ctx: &Context, r: Rect) {
        if !self.ux.ready {
            self.ux.ready = true;
            // Folio binds Ctrl+= / Ctrl+- / Ctrl+0 itself (stepped, saved, never inside a terminal).
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            self.check_whats_new();
        }
        self.sync_theme(ctx);
        self.sync_scale(ctx);
        let focused = ctx.input(|i| i.focused);
        if self.ux.system_reduced.is_none() || (focused && !self.ux.was_focused) {
            // Re-read the Windows setting whenever the window regains focus.
            self.ux.system_reduced = Some(cfg!(not(test)) && motion::system_reduced_motion());
        }
        self.ux.was_focused = focused;
        motion::set_reduced_motion(ctx, self.ux.reduced());
        // This frame's focus stops are registered while drawing (`ux.stops` keeps last frame's).
        ctx.data_mut(|d| d.insert_temp(stops_id(), Stops::default()));
        self.stage_capture(ctx, r);
        self.ux.esc_taken = false;
        self.escape_layer(ctx);
        self.ux_shortcuts(ctx, r);
        self.ux.scroll = Vec2::ZERO;
        let dialog = self.dialog.is_some();
        if dialog && !self.ux.had_dialog {
            // A sidebar or card field must not keep typing focus under a dialog.
            ctx.memory_mut(|m| m.stop_text_input());
        }
        self.ux.had_dialog = dialog;

        let overlay = self.ux.overlay_open() && !dialog;
        let opened = overlay && !self.ux.had_overlay;
        self.ux.had_overlay = overlay;
        self.ux.frozen = overlay.then_some((self.pan, self.z));
        if overlay {
            // Overlays own the wheel; the board underneath stays where it is (see ux_end).
            self.ux.scroll = ctx.input(|i| i.smooth_scroll_delta);
            ctx.input_mut(|i| {
                i.smooth_scroll_delta = Vec2::ZERO;
                i.raw_scroll_delta = Vec2::ZERO;
            });
            if opened && (self.ux.help || self.ux.settings) {
                // A card or sidebar field must not keep typing under the sheet.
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
    /// Escape closes only the topmost layer: an overlay, a menu or popover, the "What's new"
    /// card, a text field, then the keyboard focus ring. Only when none is open does it reach
    /// the board (cancel the gesture, clear the selection, leave the tool). Dialogs close
    /// themselves and a focused terminal receives the key.
    pub(crate) fn escape_layer(&mut self, ctx: &Context) {
        let editing = self.crew.relay.draft.is_some() && crate::relay::editing_focused(ctx);
        if self.dialog.is_none() && editing && !self.ux.overlay_open() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            // Editing a message on an approval card: Escape cancels the edit only. The card,
            // the terminal underneath and the board keep their state.
            self.crew.relay.draft = None;
            ctx.data_mut(|d| d.insert_temp(crate::relay::edit_id().with("focused"), false));
            ctx.memory_mut(|m| m.surrender_focus(crate::relay::edit_id()));
            ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            self.ux.esc_taken = true;
            return;
        }
        if self.dialog.is_some()
            || (self.terminal_keys() && !self.ux.overlay_open())
            || !ctx.input(|i| i.key_pressed(Key::Escape))
        {
            return;
        }
        let mut consume = true;
        if self.ux.palette.open {
            self.ux.palette.open = false;
        } else if self.ux.help {
            self.ux.help = false;
        } else if self.ux.settings {
            self.ux.settings = false;
        } else if self.lib.close_menu() {
        } else if self.crew.popover.take().is_some() {
        } else if self.ed.find.open && (self.ed.find.focused || !self.ux.typing_last) {
            // The find bar, unless another text field has the keyboard.
            self.ed.find.close();
        } else if self.ux.whats_new {
            self.dismiss_whats_new();
        } else if self.ux.typing_last {
            // egui already took focus from the field; the field still needs to see Escape (to
            // cancel a rename or clear a search) but the board must not. Park focus on a sink
            // for this frame so board shortcuts stay off, then release it in ux_end.
            ctx.memory_mut(|m| m.request_focus(Id::new("folio-escape-sink")));
            consume = false;
        } else if self.ux.focus_stop.is_some() {
            // The first Escape only drops the keyboard focus ring (egui cleared it already).
        } else {
            return;
        }
        self.ux.esc_taken = true;
        if consume {
            ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
    }
    fn ux_shortcuts(&mut self, ctx: &Context, r: Rect) {
        if self.dialog.is_some() {
            return;
        }
        let terminal = self.terminal_keys();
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
        // A focused button is not typing: ? still opens the sheet.
        let typing = ctx.wants_keyboard_input() && self.ux.focus_stop.is_none_or(|s| s.text);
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
        if terminal {
            return;
        }
        self.export_keys(ctx); // Ctrl+Shift+E, Ctrl+Shift+C (export.rs)
        self.find_keys(ctx);
        // Library, Settings and interface scale. The board never uses these chords; the
        // wheel keeps zooming the board.
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::B)) {
            self.run_cmd(palette::Cmd::Sidebar, ctx, r);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
            self.ux.settings = !self.ux.settings;
            self.ux.palette.open = false;
            self.ux.help = false;
        }
        let (bigger, smaller, reset) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::Equals)
                    | i.consume_key(Modifiers::COMMAND, Key::Plus)
                    | i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Equals)
                    | i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Plus),
                i.consume_key(Modifiers::COMMAND, Key::Minus),
                i.consume_key(Modifiers::COMMAND, Key::Num0),
            )
        });
        let step = self.ux.prefs.scale_step();
        if bigger {
            self.set_scale(ctx, (step + 1).min(SCALES.len() - 1), true);
        }
        if smaller {
            self.set_scale(ctx, step.saturating_sub(1), true);
        }
        if reset {
            self.set_scale(ctx, 1, true);
        }
    }
    /// Saves an interface scale step and applies it. `announce` shows a toast with the result.
    pub(crate) fn set_scale(&mut self, ctx: &Context, step: usize, announce: bool) {
        let want = SCALES[step.min(SCALES.len() - 1)];
        let changed = (self.ux.prefs.scale - want).abs() > 0.001;
        self.ux.prefs.scale = want;
        if changed {
            self.ux.save();
        }
        self.sync_scale(ctx);
        if announce {
            let pct = |s: f32| (s * 100.).round() as i32;
            let text = if (self.ux.scale_now - want).abs() > 0.005 {
                format!("Interface {}% · showing {}% until the window is larger", pct(want), pct(self.ux.scale_now))
            } else {
                format!("Interface {}% · Ctrl+0 resets", pct(want))
            };
            self.toast(ToastKind::Info, text);
        }
    }
    /// Applies the saved interface scale through egui's zoom factor. Scales above 100% are
    /// limited so the layout never has fewer than [`MIN_POINTS`]: at the 820×580 minimum
    /// window 125% shows as 100%, and grows as the window does.
    pub(crate) fn sync_scale(&mut self, ctx: &Context) {
        let want = self.ux.prefs.scale.clamp(SCALES[0], SCALES[SCALES.len() - 1]);
        let now = ctx.zoom_factor();
        // The window in native points, independent of the current zoom.
        let native = ctx.screen_rect().size() * now;
        let room = (native.x / MIN_POINTS.x).min(native.y / MIN_POINTS.y).max(1.);
        let eff = if want > 1. { want.min(room) } else { want };
        let eff = (eff * 200.).floor() / 200.;
        self.ux.scale_now = eff;
        if (eff - now).abs() > 0.004 {
            ctx.set_zoom_factor(eff);
            ctx.request_repaint();
        }
    }
    /// Zones Tab moves through: the topmost open layer only, else the whole window.
    fn focus_zones(&self) -> &'static [Zone] {
        if self.dialog.is_some() {
            &[Zone::Dialog]
        } else if self.ux.help {
            &[Zone::Help]
        } else if self.ux.settings {
            &[Zone::Settings]
        } else if self.lib.menu_open() {
            &[Zone::Popover]
        } else {
            &[Zone::TopBar, Zone::Sidebar, Zone::View, Zone::Dock, Zone::Board]
        }
    }
    /// Moves keyboard focus for the Tab and arrow presses taken by `input_hook`. A layer opened
    /// from the keyboard receives focus on its first control, and focus returns to the opener
    /// when it closes.
    fn focus_nav(&mut self, ctx: &Context) {
        let nav = std::mem::take(&mut self.ux.nav);
        let list = ctx.data(|d| d.get_temp::<Stops>(stops_id())).unwrap_or_default().list;
        let zones = self.focus_zones();
        let mut order = list.clone();
        reading_order(&mut order, zones);
        let layer = zones[0];
        if layer != self.ux.layer {
            if self.ux.layer == Zone::TopBar {
                // Opening a layer: remember who opened it, if the keyboard did.
                self.ux.opener = self.ux.focus_stop.map(|s| s.id);
                self.ux.autofocus = self.ux.opener.is_some();
            } else if layer == Zone::TopBar {
                if let Some(id) = self.ux.opener.take() {
                    if list.iter().any(|s| s.id == id) {
                        ctx.memory_mut(|m| m.request_focus(id));
                    }
                }
                self.ux.autofocus = false;
            }
            self.ux.layer = layer;
        }
        if self.ux.autofocus && !order.is_empty() {
            self.ux.autofocus = false;
            let inside = ctx.memory(|m| m.focused()).is_some_and(|f| order.iter().any(|s| s.id == f));
            if !inside {
                ctx.memory_mut(|m| m.request_focus(order[0].id));
                ctx.request_repaint();
            }
        }
        let mut focused = ctx.memory(|m| m.focused());
        for n in nav {
            if order.is_empty() {
                break;
            }
            let at = order.iter().position(|s| Some(s.id) == focused);
            let pool: Vec<usize> = match (n, at) {
                (Nav::Arrow(_), Some(i)) => (0..order.len()).filter(|j| order[*j].zone == order[i].zone).collect(),
                (Nav::Arrow(_), None) => continue,
                (Nav::Tab(_), _) => (0..order.len()).collect(),
            };
            let back = matches!(n, Nav::Tab(true) | Nav::Arrow(true));
            let next = match at.and_then(|i| pool.iter().position(|j| *j == i)) {
                Some(k) if back => pool[(k + pool.len() - 1) % pool.len()],
                Some(k) => pool[(k + 1) % pool.len()],
                None if back => *pool.last().unwrap(),
                None => pool[0],
            };
            focused = Some(order[next].id);
            ctx.memory_mut(|m| m.request_focus(order[next].id));
            ctx.request_repaint();
        }
        // What has focus now, for next frame's input hook and Escape.
        let id = ctx.memory(|m| m.focused());
        self.ux.focus_stop = id.and_then(|id| list.iter().find(|s| s.id == id).copied());
        self.ux.stops = list;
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
        zone(ctx, Zone::Settings);
        self.settings_ui(ctx, r);
        zone(ctx, Zone::Help);
        self.help_ui(ctx, r);
        zone(ctx, Zone::Board);
        self.palette_ui(ctx, r);
        self.focus_nav(ctx);
        ctx.memory_mut(|m| m.surrender_focus(Id::new("folio-escape-sink")));
        self.ux.typing_last = ctx.wants_keyboard_input() && self.ux.focus_stop.is_none_or(|s| s.text);
        self.absorb_notice();
        self.track_steps();
        let view = self.viewport(r);
        let dock = self.dock_rect(r);
        let lift = if self.mode_hint().is_some() { 46. } else { 0. };
        // Toasts stay in the lane left of the minimap when it sits above the dock.
        let right = match self.ux.minimap_at {
            Some(m) if m.bottom() > dock.top() - 160. && m.right() > view.center().x => m.left() - 10.,
            _ => view.right() - 12.,
        };
        let lane = Rect::from_x_y_ranges(view.left() + 12.0..=right, view.top()..=view.bottom());
        self.ux
            .toasts
            .show(ctx, pos2(view.center().x, dock.top() - 12. - lift), lane);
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
            // Drew anything: ink on paper or in a sketch, a shape, a label, or brought images.
            s[0] || items.iter().any(|o| {
                o.kind == IMAGE || o.is_shape() || (o.kind == SKETCH && o.lines.iter().any(|l| !l.is_empty()))
            }),
            s[1] || items.iter().any(|o| o.kind < SKETCH),
            s[2] || !self.data.links.is_empty(),
        ];
        if now != s {
            self.ux.prefs.steps = now;
            self.ux.save();
        }
    }
    /// The capture mode without the "-narrow" that `<mode> narrow` adds, so staged states
    /// run at the minimum size too.
    pub(crate) fn shot_mode(&self) -> &str {
        if self.ux.narrow {
            self.shot.strip_suffix("-narrow").unwrap_or(&self.shot)
        } else {
            &self.shot
        }
    }
    /// Scripted pointer for captures: `hover` rests on the Pen tool (dock hover state and
    /// tooltip), `tools` on the theme toggle while the Pen tool's mode chip shows.
    pub(crate) fn capture_input(&mut self, raw: &mut RawInput) {
        if self.frames < 30 {
            return;
        }
        let Some(r) = raw.screen_rect else { return };
        let at = match self.shot_mode() {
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
    fn stage_capture(&mut self, ctx: &Context, r: Rect) {
        if self.shot.is_empty() {
            return;
        }
        let f = self.frames;
        let mode = self.shot_mode().to_string();
        match (mode.as_str(), f) {
            // Keyboard focus: the second dock tool takes focus, then Tab moves it once.
            ("focus", 40) => {
                if let Some(s) = self.ux.stops.iter().filter(|s| s.zone == Zone::Dock).nth(1) {
                    ctx.memory_mut(|m| m.request_focus(s.id));
                }
            }
            ("focus", 50) => self.ux.nav.push(Nav::Tab(false)),
            // Interface scale at 125%, with Settings open on the scale control.
            ("scale", 1) => self.ux.prefs.scale = 1.25,
            ("scale", 40) => {
                self.ux.settings = true;
                self.ux.settings_anchor = Some(rr(r.width() - 199., 11., 36., 36.));
            }
            ("whatsnew", 1) => self.ux.whats_new = true,
            // Find on canvas with the second of three matches ringed.
            ("find", 20) => {
                self.ed.selected.clear();
                self.open_find();
                self.ed.find.query = "checkout".into();
            }
            ("find", 40) => self.find_step(r, false),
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
        assert_eq!(old.scale, 1.);
        assert_eq!(old.seen, "");
        let p = Prefs {
            dark: true,
            motion: 1,
            minimap: false,
            steps: [true, false, true],
            scale: 1.25,
            seen: RELEASE.into(),
        };
        let back: Prefs = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.scale_step(), 3);
        let ux = Ux {
            prefs: p,
            ..Default::default()
        };
        assert!(ux.reduced());
    }

    fn tab(back: bool) -> Event {
        key(Key::Tab, if back { Modifiers::SHIFT } else { Modifiers::NONE })
    }
    /// Tab walks the top bar, the library, the view controls and the dock in that order,
    /// Shift+Tab goes back, arrows move within a zone, Enter activates, and the first Escape
    /// only drops the focus ring.
    #[test]
    fn tab_order_reaches_dock_and_sidebar() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.library.hidden = false;
        let r = rr(0., 0., 1220., 770.);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        let mut zones = vec![];
        for _ in 0..400 {
            crate::test_frame(&ctx, &mut app, r, vec![tab(false)]);
            let s = app.ux.focus_stop.expect("Tab always lands on a stop");
            if zones.last() != Some(&s.zone) {
                if zones.contains(&s.zone) {
                    break; // Wrapped around.
                }
                zones.push(s.zone);
            }
        }
        assert_eq!(zones[0], Zone::TopBar, "{zones:?}");
        let pos = |z: Zone| zones.iter().position(|x| *x == z);
        let (side, view, dock) = (pos(Zone::Sidebar), pos(Zone::View), pos(Zone::Dock));
        assert!(side.is_some() && dock.is_some() && view.is_some(), "Tab reaches every zone: {zones:?}");
        assert!(side < view && view < dock, "zone order: {zones:?}");
        // Shift+Tab steps back to the previous stop.
        let here = app.ux.focus_stop.unwrap().id;
        crate::test_frame(&ctx, &mut app, r, vec![tab(false)]);
        crate::test_frame(&ctx, &mut app, r, vec![tab(true)]);
        assert_eq!(app.ux.focus_stop.unwrap().id, here);
        // Focus the dock's Select tool, arrow right to Hand, Enter activates it.
        app.tool = 0;
        let first = app.ux.stops.iter().filter(|s| s.zone == Zone::Dock).min_by(|a, b| a.rect.left().total_cmp(&b.rect.left())).unwrap().id;
        ctx.memory_mut(|m| m.request_focus(first));
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::ArrowRight, Modifiers::NONE)]);
        let focused = app.ux.focus_stop.unwrap();
        assert_eq!(focused.zone, Zone::Dock);
        assert!(focused.id != first, "arrow moved within the dock");
        assert_eq!(app.tool, 0, "arrows move focus, not the board selection");
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Enter, Modifiers::NONE)]);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        assert_eq!(app.tool, crate::tools::HAND, "Enter activates the focused tool");
        // The first Escape drops the ring and leaves the tool alone; the next one reaches the board.
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.ux.focus_stop.is_none());
        assert_eq!(app.tool, crate::tools::HAND);
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(app.tool, 0);
        // A dialog traps Tab: focus cycles through its field and buttons only.
        app.lib.group = app.data.library.group.clone();
        app.dialog = Some(Dialog::Create(false));
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, vec![]);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..8 {
            crate::test_frame(&ctx, &mut app, r, vec![tab(false)]);
            let s = app.ux.focus_stop.expect("Tab lands inside the dialog");
            assert_eq!(s.zone, Zone::Dialog);
            seen.insert(s.id);
        }
        assert!(seen.len() >= 3, "field, Cancel and Create take turns: {}", seen.len());
        app.dialog = None;
    }
    /// Escape closes only the topmost layer: Settings over a tool, a search field over the board.
    #[test]
    fn escape_closes_the_topmost_layer_only() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        app.data.library.hidden = false;
        let r = rr(0., 0., 1220., 770.);
        let esc = || vec![key(Key::Escape, Modifiers::NONE)];
        crate::test_frame(&ctx, &mut app, r, vec![]);
        app.tool = crate::tools::PEN;
        app.ux.settings = true;
        crate::test_frame(&ctx, &mut app, r, vec![]);
        crate::test_frame(&ctx, &mut app, r, esc());
        assert!(!app.ux.settings);
        assert_eq!(app.tool, crate::tools::PEN, "the board keeps its tool");
        // Typing in the library search: Escape clears the search, the board ignores it.
        let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
        crate::test_frame(&ctx, &mut app, r, vec![key(Key::P, ctrl)]);
        crate::test_frame(&ctx, &mut app, r, vec![Event::Text("zz".into())]);
        assert_eq!(app.lib_query(), "zz");
        crate::test_frame(&ctx, &mut app, r, esc());
        crate::test_frame(&ctx, &mut app, r, vec![]);
        assert_eq!(app.lib_query(), "");
        assert_eq!(app.tool, crate::tools::PEN);
        assert!(!ctx.memory(|m| m.focused().is_some()), "the escape sink lets go");
        // Nothing left on top: Escape reaches the board.
        crate::test_frame(&ctx, &mut app, r, esc());
        assert_eq!(app.tool, 0);
    }
    /// Ctrl+= / Ctrl+- / Ctrl+0 step the interface scale, persist it in settings.json, apply
    /// it as egui's zoom factor, and never shrink the layout below 820×580 points.
    #[test]
    fn ui_scale_persists_and_keeps_the_layout_floor() {
        let ctx = Context::default();
        let mut app = crate::test_app(&ctx);
        let dir = Path::new(crate::terminal::root()).join("build/qa-local");
        let path = dir.join("ux-scale-settings.json");
        let _ = fs::remove_file(&path);
        app.ux.prefs_path = Some(path.clone());
        // Like eframe: the window has a fixed native size and egui's points shrink as the
        // zoom factor grows.
        let frame = |app: &mut App, native: Vec2, ev: Vec<Event>| {
            let r = Rect::from_min_size(Pos2::ZERO, native / ctx.zoom_factor());
            crate::test_frame(&ctx, app, r, ev);
        };
        let wide = vec2(1220., 770.);
        let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
        frame(&mut app, wide, vec![]);
        assert!(!ctx.options(|o| o.zoom_with_keyboard), "Folio owns the scale keys");
        frame(&mut app, wide, vec![key(Key::Equals, ctrl)]);
        frame(&mut app, wide, vec![]);
        assert!((app.ux.prefs.scale - 1.1).abs() < 1e-4);
        assert!((ctx.zoom_factor() - 1.1).abs() < 0.01, "zoom {}", ctx.zoom_factor());
        assert!((Prefs::load(&path).scale - 1.1).abs() < 1e-4, "saved to settings.json");
        for _ in 0..3 {
            frame(&mut app, wide, vec![key(Key::Equals, ctrl)]);
        }
        frame(&mut app, wide, vec![]);
        assert!((app.ux.prefs.scale - 1.25).abs() < 1e-4, "stops at the largest step");
        assert!((ctx.zoom_factor() - 1.25).abs() < 0.01, "a 1220x770 window has room for 125%");
        frame(&mut app, wide, vec![key(Key::Num0, ctrl)]);
        assert!((Prefs::load(&path).scale - 1.).abs() < 1e-4);
        frame(&mut app, wide, vec![key(Key::Minus, ctrl)]);
        assert!((Prefs::load(&path).scale - 0.9).abs() < 1e-4);
        // At the minimum window, 125% shows as 100% so nothing clips; the choice is kept.
        let narrow = vec2(820., 580.);
        app.set_scale(&ctx, 3, false);
        for _ in 0..3 {
            frame(&mut app, narrow, vec![]);
        }
        assert!((app.ux.prefs.scale - 1.25).abs() < 1e-4);
        assert!((app.ux.scale_now - 1.).abs() < 0.01, "limited to {}", app.ux.scale_now);
        assert!(ctx.screen_rect().width() >= MIN_POINTS.x - 0.5 && ctx.screen_rect().height() >= MIN_POINTS.y - 0.5);
        // Growing the window lets the saved scale through again.
        for _ in 0..3 {
            frame(&mut app, wide, vec![]);
        }
        assert!((app.ux.scale_now - 1.25).abs() < 0.01);
        // A new session reads the saved scale back.
        assert!((Prefs::load(&path).scale - 1.25).abs() < 1e-4);
        let _ = fs::remove_file(&path);
    }
    #[test]
    fn reading_order_groups_rows() {
        let s = |zone, x: f32, y: f32| Stop { zone, id: Id::new((x as i32, y as i32)), rect: rr(x, y, 20., 20.), text: false };
        let mut v = vec![s(Zone::Dock, 50., 700.), s(Zone::TopBar, 300., 12.), s(Zone::TopBar, 20., 15.), s(Zone::Sidebar, 10., 100.), s(Zone::Board, 0., 0.)];
        reading_order(&mut v, &[Zone::TopBar, Zone::Sidebar, Zone::Dock]);
        let xs: Vec<f32> = v.iter().map(|s| s.rect.left()).collect();
        assert_eq!(xs, vec![20., 300., 10., 50.], "zone order, then rows left to right; other zones dropped");
    }
}
