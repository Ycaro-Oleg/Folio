//! Shapes drawn straight on the board: rectangles, ellipses, arrows and text labels,
//! plus the geometry of selection handles. Everything is painted as vectors at the
//! current zoom, so shapes and text stay crisp at any scale.
use super::*;

const OUTLINE: [f32; 3] = [2.0, 3.2, 5.6];
const TEXT_SIZES: [f32; 3] = [18., 26., 40.];
const LABEL_SIZES: [f32; 3] = [15., 18., 24.];

pub(crate) fn outline_width(pen: Pen) -> f32 {
    OUTLINE[(pen.size as usize).min(2)]
}
pub(crate) fn text_size(o: &Item) -> f32 {
    let i = (o.pen.size as usize).min(2);
    if o.kind == TEXT {
        TEXT_SIZES[i]
    } else {
        LABEL_SIZES[i]
    }
}
pub(crate) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
/// Fill of a rectangle or ellipse on the active theme, None for outlines (also used by export.rs).
pub(crate) fn fill_color(o: &Item) -> Option<Color32> {
    let th = t();
    let c = ink::ink(o.pen);
    match o.fill {
        // Tints come from the brighter highlighter hue, so they read as pastel on Paper and
        // as a deep wash on Night paper.
        1 => Some(mix(th.surface, ink::light(o.pen), if th.dark { 0.22 } else { 0.3 })),
        2 => Some(mix(c, th.surface, if th.dark { 0.14 } else { 0.08 })),
        _ => None,
    }
}
/// Color of text drawn inside a shape: paper-colored on solid fills, the ink elsewhere
/// (softened toward the theme ink on Night paper so labels stay legible on washes).
pub(crate) fn label_color(o: &Item) -> Color32 {
    let th = t();
    if o.fill == 2 && o.kind != ARROW && o.kind != TEXT {
        if th.dark {
            th.paper
        } else {
            th.surface
        }
    } else if th.dark && o.kind != TEXT {
        mix(ink::ink(o.pen), th.ink, 0.45)
    } else {
        ink::ink(o.pen)
    }
}
fn font(o: &Item, z: f32) -> FontId {
    FontId::proportional((text_size(o) * z).max(1.))
}
/// Size of a text label in board units, used to auto-fit its box.
pub(crate) fn text_box(ctx: &Context, o: &Item) -> Vec2 {
    let shown = if o.body.is_empty() { "M" } else { &o.body };
    let g = ctx.fonts(|f| f.layout_no_wrap(shown.to_string(), font(o, 1.), t().ink));
    vec2(g.size().x.max(text_size(o) * 0.6) + 12., g.size().y + 8.)
}
/// Paint a shape into screen rect `r` at zoom `z`. `fade` previews erasing; `editing`
/// skips the text that the open text field is showing.
pub(crate) fn paint(p: &Painter, o: &Item, r: Rect, z: f32, fade: bool, editing: bool) {
    let shade = |c: Color32| if fade { ink::faded(c) } else { c };
    let col = shade(ink::ink(o.pen));
    let w = (outline_width(o.pen) * z).max(0.6);
    match o.kind {
        RECT => {
            let rad = (10. * z).min(r.width() * 0.25).min(r.height() * 0.25).clamp(0., 255.) as u8;
            p.rect(
                r,
                rad,
                fill_color(o).map(shade).unwrap_or(Color32::TRANSPARENT),
                Stroke::new(w, col),
                StrokeKind::Middle,
            );
        }
        ELLIPSE => {
            let radius = r.size() * 0.5;
            if let Some(f) = fill_color(o) {
                // Reach under the outline so no paper shows between fill and stroke edges.
                p.add(Shape::ellipse_filled(r.center(), radius + Vec2::splat(w * 0.3), shade(f)));
            }
            p.add(Shape::ellipse_stroke(r.center(), radius, Stroke::new(w, col)));
        }
        ARROW => {
            let pts: Vec<Pos2> = o.path().into_iter().map(|q| r.min + (q - o.rect().min) * z).collect();
            arrow(p, &pts, w, col, o.fill);
        }
        _ => {}
    }
    if editing || o.body.trim().is_empty() {
        return;
    }
    let tc = shade(label_color(o));
    match o.kind {
        TEXT => {
            let g = p.layout_no_wrap(o.body.clone(), font(o, z), tc);
            p.galley(r.min + vec2(6., 4.) * z, g, tc);
        }
        RECT | ELLIPSE => {
            let inner = if o.kind == ELLIPSE {
                r.shrink2(r.size() * 0.15)
            } else {
                r.shrink(10. * z)
            };
            let g = p.layout(o.body.clone(), font(o, z), tc, inner.width().max(8.));
            let at = r.center() - g.size() * 0.5;
            p.with_clip_rect(r.intersect(p.clip_rect())).galley(at, g, tc);
        }
        ARROW => {
            let mid = r.min + (links::path_mid(&o.path()) - o.rect().min) * z;
            let g = p.layout(o.body.clone(), font(o, z), tc, 240. * z);
            let chip = Rect::from_center_size(mid, g.size() + vec2(12., 6.) * z);
            p.rect_filled(chip, (6. * z).min(255.) as u8, t().surface);
            p.galley(chip.center() - g.size() * 0.5, g, tc);
        }
        _ => {}
    }
}
/// Arrow along a path (two points when straight) with round caps and open chevron heads.
/// `mode`: 0 head at the end, 1 none, 2 both ends.
pub(crate) fn arrow(p: &Painter, pts: &[Pos2], w: f32, col: Color32, mode: u8) {
    let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else { return };
    let stroke = Stroke::new(w, col);
    if pts.len() == 2 {
        p.line_segment([a, b], stroke);
    } else {
        p.add(Shape::line(pts.to_vec(), stroke));
    }
    p.circle_filled(a, w * 0.5, col);
    p.circle_filled(b, w * 0.5, col);
    for [left, tip, right] in heads(pts, w, mode) {
        for wing in [left, right] {
            p.line_segment([tip, wing], stroke);
            p.circle_filled(wing, w * 0.5, col);
        }
    }
}
/// Chevron heads of an arrow path drawn `w` wide, as (wing, tip, wing). `mode` as in [`arrow`].
/// Shared with export.rs, which calls it in board units so exports match the board at 100%.
pub(crate) fn heads(pts: &[Pos2], w: f32, mode: u8) -> Vec<[Pos2; 3]> {
    let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else { return vec![] };
    let len: f32 = pts.windows(2).map(|s| s[0].distance(s[1])).sum();
    if mode == 1 || len < 1. {
        return vec![];
    }
    let head = (9. + w * 2.6).min(len * 0.45);
    let mut tips = vec![(b, links::arrival(pts, true, head))];
    if mode == 2 {
        tips.push((a, links::arrival(pts, false, head)));
    }
    tips.into_iter()
        .map(|(tip, d)| {
            let wing = |side: f32| tip - d * head + d.rot90() * side * head * 0.58;
            [wing(-1.), tip, wing(1.)]
        })
        .collect()
}
/// Handle centers: corners nw, ne, se, sw, then edges n, e, s, w.
pub(crate) fn handles(r: Rect) -> [Pos2; 8] {
    [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.center_top(),
        r.right_center(),
        r.center_bottom(),
        r.left_center(),
    ]
}
pub(crate) fn handle_cursor(h: usize) -> CursorIcon {
    match h {
        0 | 2 => CursorIcon::ResizeNwSe,
        1 | 3 => CursorIcon::ResizeNeSw,
        4 | 6 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeHorizontal,
    }
}
/// Apply a handle drag of `d` (board units) to `orig`, keeping at least `min`.
/// `keep` preserves the aspect ratio on corner handles.
pub(crate) fn drag_handle(orig: Rect, h: usize, d: Vec2, min: Vec2, keep: bool) -> Rect {
    let (mut l, mut t, mut r, mut b) = (orig.left(), orig.top(), orig.right(), orig.bottom());
    let left = matches!(h, 0 | 3 | 7);
    let right = matches!(h, 1 | 2 | 5);
    let top = matches!(h, 0 | 1 | 4);
    let bottom = matches!(h, 2 | 3 | 6);
    if left {
        l = (l + d.x).min(r - min.x);
    }
    if right {
        r = (r + d.x).max(l + min.x);
    }
    if top {
        t = (t + d.y).min(b - min.y);
    }
    if bottom {
        b = (b + d.y).max(t + min.y);
    }
    if keep && h < 4 && orig.width() > 0. && orig.height() > 0. {
        let s = ((r - l) / orig.width()).max((b - t) / orig.height());
        let (w, hh) = (orig.width() * s, orig.height() * s);
        if left {
            l = r - w
        } else {
            r = l + w
        }
        if top {
            t = b - hh
        } else {
            b = t + hh
        }
    }
    Rect::from_min_max(pos2(l, t), pos2(r, b))
}
/// One selection handle: a small paper square with an accent edge.
pub(crate) fn paint_handle(p: &Painter, c: Pos2, hot: f32) {
    let th = t();
    let r = Rect::from_center_size(c, vec2(9., 9.) + Vec2::splat(hot * 2.));
    p.rect(
        r,
        2,
        mix(th.surface, th.accent, hot * 0.35),
        Stroke::new(1.5_f32, th.accent),
        StrokeKind::Middle,
    );
}
/// Arrow end handle. Bound ends are filled with the accent so attachment reads at a glance.
pub(crate) fn paint_end(p: &Painter, c: Pos2, hot: f32, bound: bool) {
    let th = t();
    // Small enough to leave the arrowhead readable; the hit target is larger (canvas.rs).
    let r = 4.5 + hot * 1.5;
    if bound {
        p.circle(c, r, th.accent, Stroke::new(1.5_f32, th.surface));
        p.circle_stroke(c, r + 1.25, Stroke::new(1.0_f32, fade(th.accent, 0.5)));
    } else {
        p.circle(c, r, mix(th.surface, th.accent, hot * 0.3), Stroke::new(1.5_f32, th.accent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_resize_and_clamp() {
        let r = rr(0., 0., 100., 50.);
        assert_eq!(drag_handle(r, 2, vec2(20., 10.), vec2(10., 10.), false), rr(0., 0., 120., 60.));
        assert_eq!(drag_handle(r, 0, vec2(20., 10.), vec2(10., 10.), false), rr(20., 10., 80., 40.));
        assert_eq!(drag_handle(r, 5, vec2(-200., 99.), vec2(10., 10.), false), rr(0., 0., 10., 50.));
        assert_eq!(drag_handle(r, 4, vec2(5., -30.), vec2(10., 10.), false), rr(0., -30., 100., 80.));
        let kept = drag_handle(r, 2, vec2(100., 0.), vec2(10., 10.), true);
        assert_eq!(kept, rr(0., 0., 200., 100.));
    }
}
