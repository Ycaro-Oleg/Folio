//! Minimap in the bottom-right corner: items as tinted blocks, the visible area as a frame.
//! Click or drag to move the view. It hides itself while the whole board is already visible.
use super::*;

/// Maps board coordinates into a minimap rectangle and back.
#[derive(Clone, Copy, Debug)]
pub struct MiniMap {
    pub world: Rect,
    pub inner: Rect,
    pub scale: f32,
}
impl MiniMap {
    /// Fits `world` inside a box of at most `max` points, never smaller than `min`.
    pub fn new(world: Rect, max: Vec2, min: Vec2) -> Self {
        let scale = (max.x / world.width()).min(max.y / world.height());
        let size = (world.size() * scale).max(min);
        Self {
            world,
            inner: Rect::from_min_size(Pos2::ZERO, size),
            scale,
        }
    }
    pub fn place(mut self, min: Pos2) -> Self {
        self.inner = Rect::from_min_size(min, self.inner.size());
        self
    }
    pub fn to_mini(&self, p: Pos2) -> Pos2 {
        self.inner.center() + (p - self.world.center()) * self.scale
    }
    pub fn to_world(&self, p: Pos2) -> Pos2 {
        self.world.center() + (p - self.inner.center()) / self.scale
    }
    pub fn rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.to_mini(r.min), self.to_mini(r.max))
    }
}

impl App {
    /// The part of the board visible below the top bar, in board coordinates.
    pub(crate) fn visible_world(&self, r: Rect) -> Rect {
        let view = self.viewport(r);
        let origin = view.center() - vec2(0., 14.) + self.pan;
        let w = |s: Pos2| ((s - origin) / self.z).to_pos2();
        Rect::from_min_max(w(pos2(view.left(), TOPBAR)), w(view.max))
    }
    /// Pans so a board point sits at the center of the view.
    pub(crate) fn center_on(&mut self, world: Pos2) {
        self.pan = -world.to_vec2() * self.z;
    }
    pub(crate) fn minimap(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let th = t();
        let view = self.viewport(r);
        let seen = self.visible_world(r);
        let bounds = self
            .data
            .items
            .iter()
            .fold(Rect::NOTHING, |b, o| b.union(rr(o.x, o.y, o.w, o.h)));
        let fits = !bounds.is_positive() || seen.contains_rect(bounds);
        let drag_id = Id::new("minimap-drag");
        let dragging = ctx.data(|d| d.get_temp::<bool>(drag_id)).unwrap_or(false);
        let show = self.ux.prefs.minimap && bounds.is_positive() && (!fits || dragging);
        let k = motion::fade(ctx, Id::new("minimap"), show, 0.18);
        self.ux.minimap_at = None;
        if k <= 0.01 {
            return;
        }
        let world = bounds.union(seen).expand(80.);
        // Smaller on narrow windows so it never crowds the board.
        let max = if view.width() < 760. { vec2(140., 92.) } else { vec2(184., 118.) };
        let map = MiniMap::new(world, max, vec2(84., 56.));
        let size = map.inner.size() + vec2(16., 16.);
        let dock = self.dock_rect(r);
        let mut frame = Rect::from_min_size(view.right_bottom() - size - vec2(16., 16.), size);
        if frame.left() < dock.right() + 12. {
            // Narrow boards: sit above the dock instead of beside it.
            frame = frame.translate(vec2(0., dock.top() - 12. - frame.bottom()));
        }
        frame = frame.translate(vec2(0., (1. - k) * 8.));
        // Toasts keep clear of it (ux_end).
        self.ux.minimap_at = Some(frame);
        let map = map.place(frame.min + vec2(8., 8.));
        let res = ui
            .interact(frame, Id::new("minimap"), Sense::click_and_drag())
            .on_hover_cursor(if dragging { CursorIcon::Grabbing } else { CursorIcon::Grab });
        let mut p = ui.painter().clone();
        p.multiply_opacity(k);
        let hover = motion::fade(ctx, Id::new("minimap-h"), res.hovered() || dragging, 0.12);
        elevated(&p, frame, 14, mix(th.surface, th.raised, hover), th.line_soft, 1);
        let clip = p.with_clip_rect(map.inner.expand(1.));
        // Frames first, as faint regions under the rest.
        let frames = self.data.items.iter().filter(|o| o.kind == FRAME);
        for o in frames.chain(self.data.items.iter().filter(|o| o.kind != FRAME)) {
            let b = map.rect(rr(o.x, o.y, o.w, o.h));
            let b = Rect::from_center_size(b.center(), b.size().max(vec2(3., 3.)));
            let (fill, edge) = match o.kind {
                k if k < SKETCH => (th.terminal, workspace::TINT[o.tint.min(4)]),
                NOTE => (th.note, mix(th.note, Color32::BLACK, 0.15)),
                IMAGE => (th.info_soft, th.line),
                FRAME => (fade(th.surface, 0.5), th.line),
                _ => (th.sheet, th.line),
            };
            clip.rect(b, 2, fill, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
            if self.focus == Some(o.id) {
                clip.rect_stroke(b.expand(1.5), 3, Stroke::new(1.5_f32, th.accent), StrokeKind::Outside);
            }
        }
        let frame_rect = map.rect(seen).intersect(map.inner);
        clip.rect(
            frame_rect,
            3,
            fade(th.accent, 0.10),
            Stroke::new(1.5_f32, th.accent),
            StrokeKind::Inside,
        );
        if res.drag_started() || res.clicked() || res.dragged() {
            if let Some(pos) = res.interact_pointer_pos() {
                self.center_on(map.to_world(map.inner.clamp(pos)));
            }
        }
        let now_dragging = res.dragged() || (res.drag_started() && !res.drag_stopped());
        if now_dragging != dragging {
            ctx.data_mut(|d| d.insert_temp(drag_id, now_dragging));
        }
        if !now_dragging && res.hovered() {
            res.on_hover_ui(|ui| theme::tip_ui(ui, "Minimap", "Click or drag to move the view", ""));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimap_roundtrip_and_navigation() {
        let world = Rect::from_min_max(pos2(-1000., -400.), pos2(1000., 400.));
        let map = MiniMap::new(world, vec2(200., 120.), vec2(80., 60.)).place(pos2(500., 300.));
        assert!((map.scale - 0.1).abs() < 1e-5);
        assert_eq!(map.inner.size(), vec2(200., 80.));
        let p = pos2(250., -120.);
        let back = map.to_world(map.to_mini(p));
        assert!((back - p).length() < 1e-3);
        assert_eq!(map.to_mini(world.center()), map.inner.center());
        // Tiny boards keep the minimum size.
        let small = MiniMap::new(Rect::from_min_size(Pos2::ZERO, vec2(10., 10.)), vec2(200., 120.), vec2(80., 60.));
        assert!(small.inner.width() >= 80. && small.inner.height() >= 60.);
    }
}
