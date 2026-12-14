//! Design tokens, the active theme and the small drawing kit every module shares.
//!
//! Read colors through [`t()`], which returns the active [`Theme`] (Paper or Night paper).
//! The legacy constants (`PAPER`, `CARD`, `INK`…) stay as aliases of the Paper palette so
//! older code keeps compiling. Migrate raw painter calls to `t().surface`, `t().ink` and so on.
use super::*;
use eframe::egui::epaint::Shadow;
use std::cell::Cell;

/// One complete color palette. Both themes share the same field meanings.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    /// Board background under the grain texture.
    pub paper: Color32,
    /// Base color and amplitude of the generated grain texture.
    pub grain: [u8; 3],
    pub grain_amp: i16,
    /// Dot grid on the board.
    pub dot: Color32,
    /// Chrome bars, dock, sidebar and cards.
    pub surface: Color32,
    /// Popovers, palette, toasts and dialogs (one step above `surface`).
    pub raised: Color32,
    /// Inputs, segmented tracks and keycaps (one step below `surface`).
    pub sunken: Color32,
    pub ink: Color32,
    pub muted: Color32,
    /// Placeholders, disabled text, tertiary icons.
    pub faint: Color32,
    pub line: Color32,
    pub line_soft: Color32,
    /// Opaque hover fill for rows on `surface` (kept for the legacy `HOVER`).
    pub hover: Color32,
    /// Translucent overlays for hover and press on any surface.
    pub tint_hover: Color32,
    pub tint_press: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Text and icons drawn on `accent`.
    pub accent_ink: Color32,
    pub accent_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    /// Text and icons drawn on `danger` (destructive buttons).
    pub danger_ink: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub info: Color32,
    pub info_soft: Color32,
    /// Sticky note paper.
    pub note: Color32,
    /// Drawing paper for sketch illustrations and the ink drawn on it.
    pub sheet: Color32,
    pub sheet_ink: Color32,
    /// Terminal body background.
    pub terminal: Color32,
    /// Agent identity: provider marks, role and pane accents, the asking status, particles.
    pub agents: Agents,
    /// Shadow color at full strength; elevation levels scale it.
    pub shadow: Color32,
    /// Modal veil over the board.
    pub veil: Color32,
}

/// Paper: cream grain, warm ink, forest green.
pub const LIGHT: Theme = Theme {
    dark: false,
    paper: Color32::from_rgb(249, 240, 211),
    grain: [245, 235, 204],
    grain_amp: 4,
    dot: Color32::from_rgba_premultiplied(0, 0, 0, 39),
    surface: Color32::from_rgb(255, 251, 236),
    raised: Color32::from_rgb(255, 253, 246),
    sunken: Color32::from_rgb(244, 237, 215),
    ink: Color32::from_rgb(51, 51, 39),
    muted: Color32::from_rgb(108, 102, 81),
    // At least 3:1 on every surface (WCAG non-text contrast); text that informs uses `muted`.
    faint: Color32::from_rgb(136, 129, 104),
    line: Color32::from_rgb(211, 199, 162),
    line_soft: Color32::from_rgb(229, 220, 191),
    hover: Color32::from_rgb(238, 230, 202),
    tint_hover: Color32::from_rgba_premultiplied(0, 0, 0, 15),
    tint_press: Color32::from_rgba_premultiplied(0, 0, 0, 28),
    accent: Color32::from_rgb(29, 94, 73),
    accent_hover: Color32::from_rgb(36, 110, 86),
    accent_ink: Color32::from_rgb(255, 251, 236),
    accent_soft: Color32::from_rgb(224, 233, 208),
    danger: Color32::from_rgb(176, 58, 40),
    danger_soft: Color32::from_rgb(247, 224, 210),
    danger_ink: Color32::from_rgb(255, 251, 236),
    warning: Color32::from_rgb(168, 112, 18),
    warning_soft: Color32::from_rgb(248, 233, 192),
    success: Color32::from_rgb(38, 120, 76),
    success_soft: Color32::from_rgb(221, 236, 212),
    info: Color32::from_rgb(63, 102, 170),
    info_soft: Color32::from_rgb(224, 230, 238),
    note: Color32::from_rgb(255, 226, 139),
    sheet: Color32::from_rgb(255, 251, 236),
    sheet_ink: Color32::from_rgb(51, 51, 39),
    terminal: Color32::from_rgb(32, 34, 32),
    agents: AGENTS_LIGHT,
    shadow: Color32::from_rgba_premultiplied(22, 17, 6, 72),
    veil: Color32::from_rgba_premultiplied(24, 20, 10, 92),
};

/// Night paper: warm charcoal, warm off-white ink, lifted mint accent.
pub const NIGHT: Theme = Theme {
    dark: true,
    paper: Color32::from_rgb(35, 33, 30),
    grain: [36, 34, 30],
    grain_amp: 3,
    dot: Color32::from_rgba_premultiplied(26, 24, 20, 26),
    surface: Color32::from_rgb(44, 41, 37),
    raised: Color32::from_rgb(51, 48, 43),
    sunken: Color32::from_rgb(31, 29, 26),
    ink: Color32::from_rgb(237, 231, 215),
    muted: Color32::from_rgb(171, 163, 143),
    faint: Color32::from_rgb(138, 132, 116),
    line: Color32::from_rgb(76, 71, 63),
    line_soft: Color32::from_rgb(60, 57, 51),
    hover: Color32::from_rgb(58, 55, 49),
    tint_hover: Color32::from_rgba_premultiplied(16, 15, 13, 16),
    tint_press: Color32::from_rgba_premultiplied(28, 27, 24, 28),
    accent: Color32::from_rgb(112, 192, 154),
    accent_hover: Color32::from_rgb(132, 206, 170),
    accent_ink: Color32::from_rgb(20, 31, 26),
    accent_soft: Color32::from_rgb(43, 62, 52),
    danger: Color32::from_rgb(234, 124, 102),
    danger_soft: Color32::from_rgb(74, 45, 38),
    // White on the lifted coral reads at 2.8:1; warm charcoal reads at 6.2:1.
    danger_ink: Color32::from_rgb(36, 24, 20),
    warning: Color32::from_rgb(230, 182, 94),
    warning_soft: Color32::from_rgb(70, 57, 33),
    success: Color32::from_rgb(124, 200, 146),
    success_soft: Color32::from_rgb(42, 62, 47),
    info: Color32::from_rgb(140, 176, 236),
    info_soft: Color32::from_rgb(43, 52, 66),
    note: Color32::from_rgb(96, 80, 43),
    // Sketch sheets follow the cards on Night paper (light strokes on a lifted surface).
    sheet: Color32::from_rgb(58, 54, 48),
    sheet_ink: Color32::from_rgb(237, 231, 215),
    terminal: Color32::from_rgb(24, 25, 23),
    agents: AGENTS_NIGHT,
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 150),
    veil: Color32::from_rgba_premultiplied(8, 7, 5, 128),
};

/// Agent identity colors, part of each [`Theme`] as `t().agents`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Agents {
    /// Brand-neutral provider marks: Claude clay, Codex graphite, Gemini blue, shell olive.
    pub provider: [Color32; 4],
    /// Glyph on a provider mark.
    pub provider_ink: Color32,
    /// Role accents: Planner, Builder, Reviewer, Researcher, Custom.
    pub role: [Color32; 5],
    /// Terminal pane accents (header rule, picker swatches); the first is the theme accent.
    pub pane: [Color32; 5],
    /// Status of an agent that needs the user: a question, an approval or a choice.
    pub ask: Color32,
    /// Context particles travelling along links, and the review highlight.
    pub spark: Color32,
}
/// Deep accents for Paper.
pub const AGENTS_LIGHT: Agents = Agents {
    provider: [
        Color32::from_rgb(190, 94, 58),
        Color32::from_rgb(46, 50, 56),
        Color32::from_rgb(54, 104, 206),
        Color32::from_rgb(108, 102, 81),
    ],
    provider_ink: Color32::from_rgb(255, 251, 236),
    role: [
        Color32::from_rgb(64, 92, 170),
        Color32::from_rgb(29, 104, 74),
        Color32::from_rgb(132, 66, 140),
        Color32::from_rgb(150, 98, 18),
        Color32::from_rgb(82, 90, 96),
    ],
    pane: [
        Color32::from_rgb(29, 94, 73),
        Color32::from_rgb(63, 108, 185),
        Color32::from_rgb(147, 85, 169),
        Color32::from_rgb(194, 94, 49),
        Color32::from_rgb(74, 80, 83),
    ],
    ask: Color32::from_rgb(184, 82, 28),
    spark: Color32::from_rgb(222, 150, 38),
};
/// The same accents lifted for Night paper.
pub const AGENTS_NIGHT: Agents = Agents {
    provider: [
        Color32::from_rgb(226, 138, 102),
        Color32::from_rgb(206, 210, 216),
        Color32::from_rgb(128, 166, 240),
        Color32::from_rgb(171, 163, 143),
    ],
    provider_ink: Color32::from_rgb(28, 27, 24),
    role: [
        Color32::from_rgb(140, 172, 238),
        Color32::from_rgb(118, 200, 150),
        Color32::from_rgb(206, 150, 216),
        Color32::from_rgb(232, 182, 96),
        Color32::from_rgb(172, 178, 184),
    ],
    pane: [
        Color32::from_rgb(112, 192, 154),
        Color32::from_rgb(132, 166, 230),
        Color32::from_rgb(196, 146, 214),
        Color32::from_rgb(230, 146, 104),
        Color32::from_rgb(160, 166, 170),
    ],
    ask: Color32::from_rgb(240, 152, 98),
    spark: Color32::from_rgb(236, 176, 74),
};

// Legacy aliases of the Paper palette. New code should read `t()` instead.
#[allow(dead_code)]
pub(crate) const PAPER: Color32 = LIGHT.paper;
#[cfg(test)]
pub(crate) const CARD: Color32 = LIGHT.surface;
#[allow(dead_code)]
pub(crate) const INK: Color32 = LIGHT.ink;
#[allow(dead_code)]
pub(crate) const SOFT: Color32 = LIGHT.muted;
#[allow(dead_code)]
pub(crate) const GREEN: Color32 = LIGHT.accent;

/// Spacing scale.
#[allow(dead_code)]
pub mod space {
    pub const XS: f32 = 4.;
    pub const S: f32 = 8.;
    pub const M: f32 = 12.;
    pub const L: f32 = 16.;
    pub const XL: f32 = 24.;
    pub const XXL: f32 = 32.;
}
/// Corner radius scale.
#[allow(dead_code)]
pub mod radius {
    pub const SM: u8 = 6;
    pub const MD: u8 = 10;
    pub const LG: u8 = 14;
    pub const XL: u8 = 20;
    pub const PILL: u8 = 255;
}
/// Type scale in points.
#[allow(dead_code)]
pub mod size {
    pub const MICRO: f32 = 11.;
    pub const CAPTION: f32 = 12.;
    pub const SMALL: f32 = 13.;
    pub const BODY: f32 = 14.;
    pub const HEADING: f32 = 15.;
    pub const TITLE: f32 = 19.;
    pub const BRAND: f32 = 22.;
}
/// Height of the top bar. Legacy buttons above this line use chrome colors.
pub const TOPBAR: f32 = 58.;

thread_local! {
    static CURRENT: Cell<Theme> = const { Cell::new(LIGHT) };
}
/// The active theme. Cheap to call: it copies a small struct.
pub fn t() -> Theme {
    CURRENT.with(|c| c.get())
}
pub fn set_theme(theme: Theme) {
    CURRENT.with(|c| c.set(theme))
}
#[allow(dead_code)]
pub fn is_dark() -> bool {
    t().dark
}
/// Runs `f` with another theme active, for code drawn on a surface that keeps a fixed palette.
#[allow(dead_code)]
pub fn with<R>(theme: Theme, f: impl FnOnce() -> R) -> R {
    let old = t();
    set_theme(theme);
    let out = f();
    set_theme(old);
    out
}

/// Linear mix of two colors in gamma space (good enough for UI tints).
pub fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let k = k.clamp(0., 1.);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}
/// Multiplies a color's opacity (premultiplied).
pub fn fade(c: Color32, k: f32) -> Color32 {
    c.gamma_multiply(k.clamp(0., 1.))
}

pub(crate) fn rr(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub(crate) fn font(size: f32, bold: bool) -> FontId {
    FontId::new(
        size,
        if bold {
            FontFamily::Name("bold".into())
        } else {
            FontFamily::Proportional
        },
    )
}
pub(crate) fn text(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32, bold: bool) {
    p.text(at, Align2::LEFT_CENTER, s, font(size, bold), col);
}
/// Text with explicit alignment; returns the painted rect.
pub(crate) fn label(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, col: Color32, bold: bool) -> Rect {
    p.text(at, align, s, font(size, bold), col)
}
/// Width of a single line of text.
pub(crate) fn measure(ctx: &Context, s: &str, size: f32, bold: bool) -> f32 {
    ctx.fonts(|f| f.layout_no_wrap(s.into(), font(size, bold), Color32::WHITE).size().x)
}
fn glyph(s: &str) -> char {
    static CODES: OnceLock<HashMap<String, u32>> = OnceLock::new();
    let map = CODES
        .get_or_init(|| serde_json::from_str(include_str!("../assets/codepoints.json")).unwrap());
    char::from_u32(*map.get(s).unwrap_or(&57400)).unwrap()
}
/// Paints a Lucide icon by name (see assets/codepoints.json).
pub(crate) fn icon(p: &Painter, at: Pos2, s: &str, size: f32, col: Color32) {
    p.text(
        at,
        Align2::CENTER_CENTER,
        glyph(s),
        FontId::new(size, FontFamily::Name("lucide".into())),
        col,
    );
}

/// Elevation levels: 1 for docks and cards, 2 for popovers and toasts, 3 for dialogs.
pub(crate) fn shadow(level: u8) -> Shadow {
    let base = t().shadow;
    let (y, blur, k) = match level {
        0 => (1, 3, 0.35),
        1 => (3, 12, 0.42),
        2 => (8, 26, 0.55),
        _ => (18, 48, 0.7),
    };
    Shadow {
        offset: [0, y],
        blur,
        spread: 0,
        color: fade(base, k),
    }
}
/// A floating surface: soft blurred shadow, fill and a hairline edge.
pub(crate) fn elevated(p: &Painter, r: Rect, rad: u8, fill: Color32, edge: Color32, level: u8) {
    p.add(shadow(level).as_shape(r, rad));
    p.rect(r, rad, fill, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
}
/// Legacy surface helper (elevation 1). Kept for cards and older call sites.
pub(crate) fn surface(p: &Painter, r: Rect, rad: u8, c: Color32, edge: Color32) {
    elevated(p, r, rad, c, edge, 1)
}
/// Keyboard focus ring: a two-point ring in `col` just outside `r`, separated from the
/// control by a hairline of the surface so it reads on accent fills too.
pub(crate) fn focus_ring(p: &Painter, r: Rect, rad: u8, col: Color32) {
    let th = t();
    p.rect_stroke(r.expand(0.5), rad, Stroke::new(1.5_f32, th.raised), StrokeKind::Outside);
    p.rect_stroke(r.expand(3.), rad.saturating_add(3), Stroke::new(2.0_f32, col), StrokeKind::Middle);
}
/// Focus ring drawn inside `r`, for rows that sit edge to edge in a list.
pub(crate) fn focus_ring_inside(p: &Painter, r: Rect, rad: u8) {
    p.rect_stroke(r, rad, Stroke::new(2.0_f32, t().accent), StrokeKind::Inside);
}

/// WCAG relative luminance of an opaque color.
#[cfg(test)]
pub(crate) fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}
/// WCAG contrast ratio between two opaque colors (1 to 21). Used by the token tests.
#[cfg(test)]
pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Draws one keycap, such as `Ctrl`, `K` or the `icon:arrow-up` form, and returns its rect.
pub(crate) fn keycap(p: &Painter, left_center: Pos2, key: &str, th: &Theme) -> Rect {
    let h = 20.;
    let icon_name = key.strip_prefix("icon:");
    let w = match icon_name {
        Some(_) => 20.,
        None => (measure(p.ctx(), key, 11.5, true) + 12.).max(20.),
    };
    let r = Rect::from_min_size(left_center - vec2(0., h / 2.), vec2(w, h));
    p.rect_filled(r.translate(vec2(0., 1.)), 5, th.line);
    p.rect(r, 5, th.sunken, Stroke::new(1.0_f32, th.line_soft), StrokeKind::Inside);
    match icon_name {
        Some(name) => icon(p, r.center(), name, 12., th.muted),
        None => {
            p.text(r.center(), Align2::CENTER_CENTER, key, font(11.5, true), th.muted);
        }
    }
    r
}
/// Width of a run of keycaps drawn with [`keys`].
pub(crate) fn keys_width(ctx: &Context, ks: &[&str]) -> f32 {
    ks.iter()
        .map(|k| match k.strip_prefix("icon:") {
            Some(_) => 20.,
            None => (measure(ctx, k, 11.5, true) + 12.).max(20.),
        })
        .sum::<f32>()
        + 4. * ks.len().saturating_sub(1) as f32
}
/// Draws keycaps right-aligned so they end at `right_center`.
pub(crate) fn keys(p: &Painter, right_center: Pos2, ks: &[&str], th: &Theme) -> Rect {
    let w = keys_width(p.ctx(), ks);
    let mut x = right_center.x - w;
    let mut out = Rect::NOTHING;
    for k in ks {
        let r = keycap(p, pos2(x, right_center.y), k, th);
        out = out.union(r);
        x = r.right() + 4.;
    }
    out
}
/// Splits a shortcut such as `Ctrl+Shift+P` into keycaps.
pub(crate) fn split_keys(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return vec![];
    }
    if s == "+" {
        return vec!["+"];
    }
    s.split('+').filter(|k| !k.is_empty()).collect()
}

/// Tooltip body: a title, an optional hint line and shortcut keycaps.
pub(crate) fn tip_ui(ui: &mut Ui, title: &str, hint: &str, shortcut: &str) {
    let th = t();
    let ks = split_keys(shortcut);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        ui.label(RichText::new(title).size(13.).color(th.ink).family(FontFamily::Name("bold".into())));
        if !ks.is_empty() {
            let w = keys_width(ui.ctx(), &ks);
            let (r, _) = ui.allocate_exact_size(vec2(w, 20.), Sense::hover());
            keys(ui.painter(), r.right_center() - vec2(0., 1.), &ks, &th);
        }
    });
    if !hint.is_empty() {
        ui.label(RichText::new(hint).size(12.).color(th.muted));
    }
}

/// Visual tone of a [`Btn`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    /// Transparent until hovered. Toolbars and icon buttons.
    Ghost,
    /// Accent fill. One per surface.
    Primary,
    /// Quiet filled button for secondary actions.
    Soft,
    /// Destructive confirmation.
    Danger,
}

/// Themed button with hover, press, focus ring, pointer cursor and a shortcut tooltip.
///
/// `Btn::new("plus", "New terminal").tone(Tone::Primary).tip("Open the agent picker").key("Ctrl+T").show(ui, rect)`
pub struct Btn<'a> {
    icon: &'a str,
    label: &'a str,
    tip: &'a str,
    hint: &'a str,
    key: &'a str,
    tone: Tone,
    selected: bool,
    enabled: bool,
    radius: Option<u8>,
    icon_size: f32,
    text_size: f32,
    align_left: bool,
    salt: Option<Id>,
}
impl<'a> Btn<'a> {
    pub fn new(icon: &'a str, label: &'a str) -> Self {
        Self {
            icon,
            label,
            tip: "",
            hint: "",
            key: "",
            tone: Tone::Ghost,
            selected: false,
            enabled: true,
            radius: None,
            icon_size: 17.,
            text_size: 14.,
            align_left: false,
            salt: None,
        }
    }
    pub fn icon(icon: &'a str) -> Self {
        Self::new(icon, "")
    }
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }
    /// Second tooltip line.
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
    /// Shortcut shown as keycaps in the tooltip, such as `Ctrl+K`.
    pub fn key(mut self, key: &'a str) -> Self {
        self.key = key;
        self
    }
    /// Draws content in `accent_ink`, for a button sitting on an accent indicator.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }
    #[allow(dead_code)]
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn radius(mut self, r: u8) -> Self {
        self.radius = Some(r);
        self
    }
    pub fn sizes(mut self, icon: f32, text: f32) -> Self {
        self.icon_size = icon;
        self.text_size = text;
        self
    }
    pub fn left(mut self) -> Self {
        self.align_left = true;
        self
    }
    pub fn id(mut self, salt: impl std::hash::Hash) -> Self {
        self.salt = Some(Id::new(salt));
        self
    }
    pub fn show(self, ui: &mut Ui, r: Rect) -> Response {
        let th = t();
        let id = match self.salt {
            Some(s) => ui.id().with(s),
            None => ui
                .id()
                .with((self.icon, self.label, self.tip, r.min.x as i32, r.min.y as i32)),
        };
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let mut res = ui.interact(r, id, sense);
        if self.enabled {
            res = res.on_hover_cursor(CursorIcon::PointingHand);
            ux::stop(ui, &res);
        }
        let ctx = ui.ctx().clone();
        let hover = motion::fade(&ctx, id.with("h"), self.enabled && res.hovered(), 0.11);
        let down = motion::fade(&ctx, id.with("d"), self.enabled && res.is_pointer_button_down_on(), 0.07);
        let rad = self.radius.unwrap_or(((r.height() * 0.32) as u8).clamp(6, 14));
        // A pressed button settles 3% smaller around its center.
        let b = r.shrink2(r.size() * 0.015 * down);
        let p = ui.painter().clone();
        let opacity = if self.enabled { 1. } else { 0.45 };
        let (fill, fg) = match self.tone {
            Tone::Ghost => (
                mix(fade(th.tint_hover, hover), th.tint_press, down),
                if self.selected { th.accent_ink } else { th.ink },
            ),
            Tone::Primary => (
                mix(mix(th.accent, th.accent_hover, hover), mix(th.accent, Color32::BLACK, 0.12), down),
                th.accent_ink,
            ),
            Tone::Soft => (
                // A step toward the ink from the surface: a light chip on Paper, a lifted one on Night.
                mix(mix(mix(th.surface, th.ink, 0.06), th.hover, hover), th.line_soft, down),
                th.ink,
            ),
            Tone::Danger => (
                mix(mix(th.danger, mix(th.danger, Color32::WHITE, 0.12), hover), mix(th.danger, Color32::BLACK, 0.12), down),
                th.danger_ink,
            ),
        };
        if matches!(self.tone, Tone::Primary | Tone::Danger) {
            p.add(shadow(0).as_shape(b, rad));
        }
        p.rect_filled(b, rad, fade(fill, opacity));
        if matches!(self.tone, Tone::Primary | Tone::Danger) {
            // Faint top highlight gives filled buttons a tactile edge.
            p.rect_stroke(b, rad, Stroke::new(1.0_f32, fade(Color32::WHITE, 0.10 * opacity)), StrokeKind::Inside);
        }
        if self.tone == Tone::Soft {
            p.rect_stroke(b, rad, Stroke::new(1.0_f32, fade(if th.dark { th.line } else { th.line_soft }, opacity)), StrokeKind::Inside);
        }
        if res.has_focus() {
            focus_ring(&p, b, rad, th.accent);
        }
        let fg = fade(fg, opacity);
        let isz = self.icon_size;
        if self.label.is_empty() {
            if !self.icon.is_empty() {
                icon(&p, b.center(), self.icon, isz, fg);
            }
        } else {
            let tw = measure(&ctx, self.label, self.text_size, true);
            let iw = if self.icon.is_empty() { 0. } else { isz + 8. };
            let x = if self.align_left {
                b.left() + 12.
            } else {
                b.center().x - (tw + iw) / 2.
            };
            if !self.icon.is_empty() {
                icon(&p, pos2(x + isz / 2., b.center().y), self.icon, isz, fg);
            }
            text(&p, pos2(x + iw, b.center().y), self.label, self.text_size, fg, true);
        }
        if !self.tip.is_empty() && self.enabled {
            let (tip, hint, key) = (self.tip.to_owned(), self.hint.to_owned(), self.key.to_owned());
            if res.has_focus() && !res.hovered() {
                // Keyboard users get the same name and shortcut the pointer would.
                res.show_tooltip_ui(|ui| tip_ui(ui, &tip, &hint, &key));
            } else {
                res = res.on_hover_ui(move |ui| tip_ui(ui, &tip, &hint, &key));
            }
        }
        res
    }
}

/// Legacy button used across the board and sidebar.
///
/// Legacy icon button used by the sidebar, cards and dialogs; follows the active theme.
pub(crate) fn btn(ui: &mut Ui, r: Rect, ic: &str, title: &str, tip: &str, active: bool) -> bool {
    let b = Btn::new(ic, title)
        .tone(if active { Tone::Primary } else { Tone::Ghost })
        .tip(tip)
        .radius(if r.height() >= 34. { 12 } else { 9 })
        .sizes(if title.is_empty() { 17. } else { 16. }, 14.);
    let b = if !title.is_empty() && !ic.is_empty() { b.left() } else { b };
    b.show(ui, r).clicked()
}

/// Segmented control with a sliding thumb. Items are (icon, label). Returns a newly picked index.
pub(crate) fn segmented(ui: &mut Ui, r: Rect, items: &[(&str, &str)], selected: usize, salt: &str) -> Option<usize> {
    let th = t();
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    p.rect(r, 10, th.sunken, Stroke::new(1.0_f32, th.line_soft), StrokeKind::Inside);
    let n = items.len().max(1) as f32;
    let w = (r.width() - 4.) / n;
    let x = motion::glide(&ctx, Id::new((salt, "thumb")), selected as f32, 0.18);
    let thumb = Rect::from_min_size(pos2(r.left() + 2. + x * w, r.top() + 2.), vec2(w, r.height() - 4.));
    p.add(shadow(0).as_shape(thumb, 8));
    p.rect(thumb, 8, th.raised, Stroke::new(1.0_f32, th.line_soft), StrokeKind::Inside);
    let mut out = None;
    for (i, (ic, name)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.left() + 2. + i as f32 * w, r.top() + 2.), vec2(w, r.height() - 4.));
        let res = ui
            .interact(cell, Id::new((salt, i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        ux::stop(ui, &res);
        if res.clicked() && i != selected {
            out = Some(i);
        }
        let hover = motion::fade(&ctx, Id::new((salt, i, "h")), res.hovered(), 0.1);
        let on = i == selected;
        let col = if on { th.ink } else { mix(th.muted, th.ink, hover) };
        let tw = measure(&ctx, name, 13., on);
        let iw = if ic.is_empty() { 0. } else { 22. };
        let x0 = cell.center().x - (tw + iw) / 2.;
        if !ic.is_empty() {
            icon(&p, pos2(x0 + 7., cell.center().y), ic, 14., if on { th.accent } else { col });
        }
        text(&p, pos2(x0 + iw, cell.center().y), name, 13., col, on);
        if res.has_focus() {
            focus_ring(&p, cell, 8, th.accent);
        }
    }
    out
}
/// Toggle switch drawn at the right edge of `r`; the whole row is clickable. Returns true when toggled.
pub(crate) fn switch(ui: &mut Ui, r: Rect, on: bool, salt: &str) -> bool {
    let th = t();
    let res = ui
        .interact(r, Id::new((salt, "switch")), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    ux::stop(ui, &res);
    let k = motion::fade(ui.ctx(), Id::new((salt, "switch-k")), on, 0.16);
    let track = Rect::from_center_size(r.right_center() - vec2(19., 0.), vec2(38., 22.));
    let p = ui.painter();
    p.rect(track, 11, mix(th.line, th.accent, k), Stroke::NONE, StrokeKind::Inside);
    let knob = pos2(track.left() + 11. + 16. * k, track.center().y);
    p.circle_filled(knob + vec2(0., 1.), 8.5, fade(Color32::BLACK, 0.12));
    p.circle_filled(knob, 8., if th.dark { th.ink } else { Color32::WHITE });
    if res.has_focus() {
        focus_ring(p, track, 11, th.accent);
    }
    res.clicked()
}

/// Board grain texture generated for the active theme.
pub(crate) fn grain(ctx: &Context) -> TextureHandle {
    let th = t();
    let mut pix = Vec::with_capacity(384 * 384);
    let mut seed = 35u32;
    let [br, bg, bb] = th.grain;
    let amp = th.grain_amp;
    for y in 0..384 {
        for x in 0..384 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let fiber = if y % 29 == 4 && (x / 5) % 7 == 0 { -(amp + amp / 2) } else { 0 };
            let n = ((seed >> 29) as i16 - 4) * amp / 4 + fiber;
            let c = |v: u8| (v as i16 + n).clamp(0, 255) as u8;
            pix.push(Color32::from_rgb(c(br), c(bg), c(bb)));
        }
    }
    ctx.load_texture(
        if th.dark { "cotton-night" } else { "cotton" },
        ColorImage {
            size: [384, 384],
            pixels: pix,
        },
        TextureOptions {
            wrap_mode: TextureWrapMode::Repeat,
            ..TextureOptions::LINEAR
        },
    )
}

/// Applies the active theme to egui's own widgets, tooltips and text fields.
pub(crate) fn apply_visuals(ctx: &Context) {
    let th = t();
    let mut v = if th.dark { Visuals::dark() } else { Visuals::light() };
    v.dark_mode = th.dark;
    v.override_text_color = Some(th.ink);
    v.panel_fill = th.paper;
    v.window_fill = th.raised;
    v.extreme_bg_color = th.sunken;
    v.faint_bg_color = th.surface;
    v.code_bg_color = th.sunken;
    v.window_stroke = Stroke::new(1.0_f32, th.line_soft);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = shadow(2);
    v.popup_shadow = shadow(2);
    v.selection.bg_fill = if th.dark {
        Color32::from_rgb(52, 84, 68)
    } else {
        Color32::from_rgb(178, 209, 185)
    };
    v.selection.stroke = Stroke::new(1.0_f32, th.accent);
    v.hyperlink_color = th.accent;
    v.warn_fg_color = th.warning;
    v.error_fg_color = th.danger;
    v.text_cursor.stroke = Stroke::new(2.0_f32, th.accent);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(8);
    }
    // A disabled board (under a dialog) tints toward this color: keep it the paper.
    v.widgets.noninteractive.weak_bg_fill = th.paper;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, th.line_soft);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, th.ink);
    v.widgets.inactive.bg_fill = th.sunken;
    v.widgets.inactive.weak_bg_fill = th.sunken;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, th.line);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, th.ink);
    v.widgets.hovered.bg_fill = th.hover;
    v.widgets.hovered.weak_bg_fill = th.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, th.line);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, th.ink);
    v.widgets.active.bg_fill = th.line_soft;
    v.widgets.active.weak_bg_fill = th.line_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, th.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, th.ink);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.interaction.tooltip_delay = 0.35;
        s.interaction.tooltip_grace_time = 0.4;
        s.interaction.show_tooltips_only_when_still = false;
        s.spacing.tooltip_width = 320.;
        s.spacing.menu_margin = Margin::symmetric(12, 9);
    });
}

/// Paper colors that modules still painting with the legacy constants produce, paired with
/// their Night paper counterparts. Includes the same colors as tinted by a disabled `Ui`
/// (the board under a dialog), whose fade target is the active paper.
///
/// Migrated to `t()` (no longer need the remap): theme, chrome, palette, help, settings,
/// welcome, toast, minimap, dialogs, library (sidebar, rows, menus, search, trash, canvas
/// items, drag ghost), export (always Paper, by design) and the agent modules: terminal
/// (its screen sits on `t().terminal`, dark in both themes), crew, relay, flow, agent,
/// context and workspace (identity colors in `t().agents`). No module outside theme.rs
/// reads the legacy aliases any more. Still listed as remapped, pending a check by their
/// owners: canvas, tools (style panel), shapes and ink. Night captures of the board, ink,
/// tools, connect, dialogs, picker and agents render identically with this pass switched
/// off, so once those four are confirmed this table and `remap_legacy` can go.
fn legacy_pairs() -> &'static [(Color32, Color32)] {
    static PAIRS: OnceLock<Vec<(Color32, Color32)>> = OnceLock::new();
    PAIRS.get_or_init(|| {
        let (l, n) = (LIGHT, NIGHT);
        let base = [
            (l.paper, n.paper),
            (l.surface, n.surface),
            (l.raised, n.raised),
            (l.sunken, n.sunken),
            (l.ink, n.ink),
            (l.muted, n.muted),
            (l.faint, n.faint),
            (l.line, n.line),
            (l.line_soft, n.line_soft),
            (l.hover, n.hover),
            (l.accent, n.accent),
            (l.accent_hover, n.accent_hover),
            (l.accent_soft, n.accent_soft),
            (l.danger, n.danger),
            (l.warning, n.warning),
            (l.success, n.success),
            (l.info, n.info),
            (l.note, n.note),
        ];
        let tint = eframe::egui::ecolor::tint_color_towards;
        base.iter()
            .copied()
            .chain(base.iter().map(|&(a, b)| (tint(a, n.paper), tint(b, n.paper))))
            .collect()
    })
}
fn is_key(c: Color32) -> bool {
    c.a() != 0 && c != Color32::PLACEHOLDER && legacy_pairs().iter().any(|(paper, _)| *paper == c)
}
fn night_color(c: &mut Color32) {
    if c.a() == 0 || *c == Color32::PLACEHOLDER {
        return;
    }
    if let Some(&(_, night)) = legacy_pairs().iter().find(|(paper, _)| paper == c) {
        *c = night;
    }
}
/// In Night paper, swaps legacy Paper colors painted this frame for their Night counterparts.
/// This lets modules that still use `CARD`, `INK`, `LINE` and friends follow the theme without
/// changes. Code that reads `t()` paints Night colors directly and is left untouched, so the
/// pass becomes a no-op as modules migrate. Images keep their colors (white tint is not a token).
pub(crate) fn remap_legacy(ctx: &Context) {
    if !t().dark {
        return;
    }
    let mut layers = vec![LayerId::background()];
    ctx.memory(|m| layers.extend(m.layer_ids()));
    ctx.graphics_mut(|g| {
        for l in layers {
            if let Some(list) = g.get_mut(l) {
                let n = list.all_entries().len();
                for i in 0..n {
                    list.mutate_shape(eframe::egui::layers::ShapeIdx(i), |cs| {
                        // Text needs a galley copy to recolor: only pay for it when it uses a key.
                        if let Shape::Text(t) = &cs.shape {
                            let hit = is_key(t.fallback_color)
                                || t.override_text_color.is_some_and(is_key)
                                || t.galley.job.sections.iter().any(|s| is_key(s.format.color));
                            if !hit {
                                return;
                            }
                        }
                        // Meshes (ink) are shared with caches: copy one only when it uses a key.
                        if let Shape::Mesh(m) = &cs.shape {
                            let mut last = Color32::TRANSPARENT;
                            if !m.vertices.iter().any(|v| v.color != last && {
                                last = v.color;
                                is_key(last)
                            }) {
                                return;
                            }
                        }
                        eframe::egui::epaint::shape_transform::adjust_colors(&mut cs.shape, night_color)
                    });
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn night_remap_is_exact_and_idempotent() {
        let mut c = INK;
        night_color(&mut c);
        assert_eq!(c, NIGHT.ink);
        let mut img = Color32::WHITE;
        night_color(&mut img);
        assert_eq!(img, Color32::WHITE, "image tints are never remapped");
        // No Night color is itself a Paper key, so remapping migrated code changes nothing.
        let n = NIGHT;
        let tokens = [
            n.paper, n.dot, n.surface, n.raised, n.sunken, n.ink, n.muted, n.faint, n.line,
            n.line_soft, n.hover, n.tint_hover, n.tint_press, n.accent, n.accent_hover, n.accent_ink,
            n.accent_soft, n.danger, n.danger_soft, n.danger_ink, n.warning, n.warning_soft, n.success,
            n.success_soft, n.info, n.info_soft, n.note, n.sheet, n.sheet_ink, n.terminal, n.shadow,
            n.veil,
        ];
        for night in tokens.into_iter().chain(legacy_pairs().iter().map(|p| p.1)) {
            let mut again = night;
            night_color(&mut again);
            assert_eq!(again, night, "{night:?} would be remapped");
        }
    }
    /// WCAG 2.1 AA over the real token pairs both themes draw: 4.5:1 for text, 3:1 for
    /// icons, placeholders and other non-text marks (`faint`).
    #[test]
    fn tokens_meet_wcag_aa_in_both_themes() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.).abs() < 0.01);
        assert!((contrast(INK, INK) - 1.).abs() < 1e-4);
        for th in [LIGHT, NIGHT] {
            let name = if th.dark { "Night" } else { "Paper" };
            let check = |what: &str, fg: Color32, bg: Color32, min: f32| {
                let c = contrast(fg, bg);
                assert!(c >= min, "{name}: {what} {fg:?} on {bg:?} is {c:.2}:1, needs {min}:1");
            };
            for (bg_name, bg) in [
                ("paper", th.paper),
                ("surface", th.surface),
                ("raised", th.raised),
                ("sunken", th.sunken),
                ("hover", th.hover),
            ] {
                check(&format!("ink on {bg_name}"), th.ink, bg, 7.);
                check(&format!("muted on {bg_name}"), th.muted, bg, 4.5);
                check(&format!("faint on {bg_name}"), th.faint, bg, 3.);
                check(&format!("accent on {bg_name}"), th.accent, bg, 4.5);
            }
            for (bg_name, bg) in [("surface", th.surface), ("raised", th.raised), ("sunken", th.sunken)] {
                check(&format!("danger on {bg_name}"), th.danger, bg, 4.5);
            }
            // Selected rows (palette, menus) keep their secondary text readable.
            check("muted on accent_soft", th.muted, th.accent_soft, 4.5);
            check("ink on accent_soft", th.ink, th.accent_soft, 7.);
            check("ink on note", th.ink, th.note, 4.5);
            // Labels on filled buttons, at rest and hovered.
            check("accent_ink on accent", th.accent_ink, th.accent, 4.5);
            check("accent_ink on accent_hover", th.accent_ink, th.accent_hover, 4.5);
            check("danger_ink on danger", th.danger_ink, th.danger, 4.5);
            // Status colors as icons on their soft badges.
            for (what, fg, bg) in [
                ("info", th.info, th.info_soft),
                ("success", th.success, th.success_soft),
                ("danger", th.danger, th.danger_soft),
                ("warning", th.warning, th.warning_soft),
            ] {
                check(&format!("{what} icon on its badge"), fg, bg, 3.);
            }
        }
    }
    #[test]
    fn legacy_aliases_follow_paper() {
        assert_eq!(CARD, LIGHT.surface);
        assert_eq!(GREEN, LIGHT.accent);
        assert_eq!(t(), LIGHT);
        let inside = with(NIGHT, || t().dark);
        assert!(inside);
        assert!(!t().dark, "with() restores the previous theme");
    }
    #[test]
    fn mix_and_keys() {
        assert_eq!(mix(Color32::BLACK, Color32::WHITE, 0.), Color32::BLACK);
        assert_eq!(mix(Color32::BLACK, Color32::WHITE, 1.), Color32::WHITE);
        assert_eq!(split_keys("Ctrl+Shift+P"), vec!["Ctrl", "Shift", "P"]);
        assert_eq!(split_keys("+"), vec!["+"]);
        assert!(split_keys("").is_empty());
    }
    #[test]
    fn agent_identity_reads_in_both_themes() {
        for th in [LIGHT, NIGHT] {
            let a = th.agents;
            for (i, c) in a.role.iter().chain([&a.ask]).enumerate() {
                assert!(contrast(*c, th.raised) >= 3., "role/ask {i} on raised, dark={}", th.dark);
            }
            for (i, c) in a.provider.iter().enumerate() {
                assert!(contrast(a.provider_ink, *c) >= 3., "provider {i} mark, dark={}", th.dark);
            }
            assert_eq!(a.pane[0], th.accent, "the first pane accent is the theme accent");
        }
    }
}