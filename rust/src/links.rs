//! Connections on the board.
//!
//! - The one link curve: Folio's green context links and the particles that carry context
//!   along them (flow.rs) share [`link_ctrl`] and [`curve`]. A link leaves the side of one
//!   item that faces the other and enters the facing side of the other, perpendicular to both.
//! - Link hit-testing, painting (hover and selection feedback) and optional link labels.
//! - Arrows bound to items: each end can follow a card, image, note, terminal, shape or text.
//!   `lines[0]` always stores the resolved path; [`settle`] recomputes it every frame from the
//!   bound items, and drops bindings whose item is gone (the end stays where it was).
use super::*;

/// Board units between a bound arrow's end and the outline it points at.
pub(crate) const GAP: f32 = 8.;
/// Segments stored for a curved arrow.
const CURVE_SEGMENTS: usize = 32;
/// Screen points within which a link reacts to the pointer.
pub(crate) const LINK_PICK: f32 = 6.;

/// Unit axis (horizontal or vertical) that dominates `d`.
fn axis(d: Vec2) -> Vec2 {
    if d.x.abs() > d.y.abs() {
        vec2(d.x.signum(), 0.)
    } else {
        vec2(0., if d.y < 0. { -1. } else { 1. })
    }
}
/// Cubic Bézier from `s` to `e` that leaves and enters along `u`: a gentle S between offset
/// ends, a straight line when they are aligned.
pub(crate) fn s_curve(s: Pos2, e: Pos2, u: Vec2) -> [Pos2; 4] {
    let c = u * (e.distance(s) * 0.42);
    [s, s + c, e - c, e]
}
pub(crate) fn bezier(c: &[Pos2; 4], t: f32) -> Pos2 {
    let m = 1. - t;
    (c[0].to_vec2() * (m * m * m)
        + c[1].to_vec2() * (3. * m * m * t)
        + c[2].to_vec2() * (3. * m * t * t)
        + c[3].to_vec2() * (t * t * t))
        .to_pos2()
}
/// `n` + 1 points along a Bézier.
pub(crate) fn sample(c: &[Pos2; 4], n: usize) -> Vec<Pos2> {
    (0..=n).map(|i| bezier(c, i as f32 / n as f32)).collect()
}
/// Control points of the link from item box `a` to item box `b`.
pub(crate) fn link_ctrl(a: Rect, b: Rect) -> [Pos2; 4] {
    let u = axis(b.center() - a.center());
    s_curve(a.center() + u * a.size() * 0.5, b.center() - u * b.size() * 0.5, u)
}
/// Point at `t` (0..=1) on the link from `a` to `b`. Flow particles ride this curve.
pub fn curve(a: Rect, b: Rect, t: f32) -> Pos2 {
    bezier(&link_ctrl(a, b), t)
}

/// Distance from `p` to the segment `a-b`.
pub(crate) fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0. {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0., 1.)
    } else {
        0.
    };
    p.distance(a + ab * t)
}
/// The link closest to `at` within `tol`, topmost first. `rects` maps item ids to boxes in the
/// same space as `at`.
pub(crate) fn link_hit(links: &[(u64, u64)], rects: &HashMap<u64, Rect>, at: Pos2, tol: f32) -> Option<(u64, u64)> {
    let mut best = None;
    let mut best_d = tol;
    for &(a, b) in links.iter().rev() {
        let (Some(ra), Some(rb)) = (rects.get(&a), rects.get(&b)) else { continue };
        let c = link_ctrl(*ra, *rb);
        if !Rect::from_points(&c).expand(tol).contains(at) {
            continue;
        }
        let pts = sample(&c, 32);
        let d = pts.windows(2).map(|w| seg_dist(at, w[0], w[1])).fold(f32::MAX, f32::min);
        if d <= best_d {
            best_d = d;
            best = Some((a, b));
        }
    }
    best
}
/// Paint a link along screen-space control points. `hot` (0..1) is the hover emphasis.
pub(crate) fn paint_link(p: &Painter, c: &[Pos2; 4], hot: f32, selected: bool) {
    let th = t();
    let len = c[0].distance(c[1]) + c[1].distance(c[2]) + c[2].distance(c[3]);
    let pts = sample(c, ((len / 7.) as usize).clamp(12, 64));
    let lift = if selected { 1. } else { hot };
    if lift > 0. {
        p.add(Shape::line(pts.clone(), Stroke::new(10_f32, fade(th.accent, 0.17 * lift))));
    }
    let w = 2. + 0.6 * lift;
    p.add(Shape::line(pts, Stroke::new(w, th.accent)));
    p.circle_filled(c[0], 4. + 0.6 * lift, th.accent);
    for wing in wings(c, 10., 6.).into_iter().flatten() {
        p.line_segment([c[3], wing], Stroke::new(w, th.accent));
        p.circle_filled(wing, w * 0.5, th.accent);
    }
    if selected {
        // The source end opens into a ring; the arrowhead marks the other end.
        p.circle(c[0], 5., th.surface, Stroke::new(1.6_f32, th.accent));
    }
}
/// The two wings of a link's arrowhead at `c[3]`: `back` along the arrival direction and
/// `side` across it. None for a degenerate curve. Shared with export.rs.
pub(crate) fn wings(c: &[Pos2; 4], back: f32, side: f32) -> Option<[Pos2; 2]> {
    let from = if c[3].distance(c[2]) > 0.5 { c[2] } else { c[0] };
    let u = (c[3] - from).normalized();
    u.is_finite().then(|| [-1., 1.].map(|n| c[3] - u * back + u.rot90() * n * side))
}
/// Font size of link labels at zoom `z`.
pub(crate) fn label_size(z: f32) -> f32 {
    (13. * z).clamp(9., 22.)
}
/// The pill around a label whose text measures `text` at font `size`, centered on `at`.
pub(crate) fn pill(at: Pos2, text: Vec2, size: f32) -> Rect {
    Rect::from_center_size(at, text + vec2(size * 1.3, size * 0.55))
}
/// Paint a link label as a small pill centered on `at`. Returns the pill.
pub(crate) fn paint_label(p: &Painter, at: Pos2, s: &str, z: f32, selected: bool) -> Rect {
    let th = t();
    let size = label_size(z);
    let g = p.layout_no_wrap(s.to_string(), FontId::proportional(size), th.ink);
    let pill = pill(at, g.size(), size);
    p.rect(
        pill,
        255,
        th.surface,
        Stroke::new(if selected { 1.6_f32 } else { 1. }, if selected { th.accent } else { fade(th.accent, 0.55) }),
        StrokeKind::Middle,
    );
    p.galley(pill.center() - g.size() * 0.5, g, th.ink);
    pill
}
/// Label of the link `(a, b)` as stored on item `a`.
pub(crate) fn label_of(items: &[Item], (a, b): (u64, u64)) -> Option<&str> {
    items
        .iter()
        .find(|o| o.id == a)?
        .link_labels
        .iter()
        .find(|(to, _)| *to == b)
        .map(|(_, s)| s.as_str())
}
/// Set or clear (empty text) the label of link `(a, b)`. Returns true when it changed.
pub(crate) fn set_label(items: &mut [Item], (a, b): (u64, u64), text: &str) -> bool {
    let text = text.trim();
    let Some(o) = items.iter_mut().find(|o| o.id == a) else { return false };
    let at = o.link_labels.iter().position(|(to, _)| *to == b);
    match at {
        Some(i) if text.is_empty() => {
            o.link_labels.remove(i);
        }
        Some(i) if o.link_labels[i].1 != text => o.link_labels[i].1 = text.to_string(),
        None if !text.is_empty() => o.link_labels.push((b, text.to_string())),
        _ => return false,
    }
    true
}
/// Forget labels of links that no longer exist. Returns true when something was dropped.
pub(crate) fn prune_labels(items: &mut [Item], links: &[(u64, u64)]) -> bool {
    let mut changed = false;
    for o in items.iter_mut().filter(|o| !o.link_labels.is_empty()) {
        let id = o.id;
        let before = o.link_labels.len();
        o.link_labels.retain(|(to, s)| !s.is_empty() && links.contains(&(id, *to)));
        changed |= o.link_labels.len() != before;
    }
    changed
}

/// Can an arrow end attach to this item? Everything but arrows and loose ink.
pub(crate) fn bindable(o: &Item) -> bool {
    !matches!(o.kind, ARROW | DRAWING)
}
fn near(o: &Item, p: Pos2, tol: f32) -> bool {
    let r = o.rect();
    if o.kind == ELLIPSE {
        let (a, b) = (r.width() * 0.5 + tol, r.height() * 0.5 + tol);
        let d = p - r.center();
        a > 0. && b > 0. && (d.x / a).powi(2) + (d.y / b).powi(2) <= 1.
    } else {
        r.expand(tol).contains(p)
    }
}
/// Topmost item an arrow end at `p` attaches to (`tol` in board units), never `skip`.
pub(crate) fn target(items: &[Item], p: Pos2, skip: u64, tol: f32) -> Option<u64> {
    items
        .iter()
        .rev()
        .find(|o| o.id != skip && o.kind != FRAME && bindable(o) && near(o, p, tol))
        .map(|o| o.id)
}
/// Binding for an arrow end dropped at `p` on `o`. Precise anchors within `snap` of the
/// center snap to it.
pub(crate) fn bind_at(o: &Item, p: Pos2, precise: bool, snap: f32) -> Bind {
    let r = o.rect();
    let mut at = [
        ((p.x - r.min.x) / r.width().max(1.)).clamp(0., 1.),
        ((p.y - r.min.y) / r.height().max(1.)).clamp(0., 1.),
    ];
    if !precise || p.distance(r.center()) <= snap {
        at = [0.5, 0.5];
    }
    Bind { to: o.id, at, precise }
}
/// Both ends on the same item only work with a precise end.
pub(crate) fn tidy(binds: &mut [Option<Bind>; 2], end: usize) {
    if let [Some(a), Some(b)] = *binds {
        if a.to == b.to && !a.precise && !b.precise {
            if let Some(mine) = binds[end].as_mut() {
                mine.precise = true;
            }
        }
    }
}
/// Where a bound end aims: its anchor when precise, else the item's center.
pub(crate) fn aim(r: Rect, b: &Bind) -> Pos2 {
    if b.precise {
        r.min + vec2(b.at[0] * r.width(), b.at[1] * r.height())
    } else {
        r.center()
    }
}
/// Where the line from `from` toward the center of `r` crosses the outline grown by `gap`.
/// None when `from` sits inside.
fn clip(r: Rect, kind: usize, from: Pos2, gap: f32) -> Option<Pos2> {
    let c = r.center();
    let d = from - c;
    let half = r.size() * 0.5 + Vec2::splat(gap);
    if d.length() < 1e-3 || half.x <= 0. || half.y <= 0. {
        return None;
    }
    let k = if kind == ELLIPSE {
        1. / ((d.x / half.x).powi(2) + (d.y / half.y).powi(2)).sqrt()
    } else {
        let kx = if d.x.abs() > 1e-6 { half.x / d.x.abs() } else { f32::MAX };
        let ky = if d.y.abs() > 1e-6 { half.y / d.y.abs() } else { f32::MAX };
        kx.min(ky)
    };
    (k < 1.).then(|| c + d * k)
}
/// Recompute an arrow's path from its free ends and the boxes of the items it is bound to.
/// `look` returns an item's box and kind. Bindings to missing items are dropped and those ends
/// stay where they were. Returns true when the arrow changed.
pub(crate) fn reroute(o: &mut Item, look: &dyn Fn(u64) -> Option<(Rect, usize)>) -> bool {
    let before = o.binds;
    let ends = o.ends();
    let mut tgt: [Option<(Rect, usize, Bind)>; 2] = [None, None];
    for (i, slot) in tgt.iter_mut().enumerate() {
        if let Some(b) = o.binds[i] {
            match look(b.to) {
                Some((r, k)) => *slot = Some((r, k, b)),
                None => o.binds[i] = None,
            }
        }
    }
    let raw = [0, 1].map(|i| tgt[i].map_or(ends[i], |(r, _, b)| aim(r, &b)));
    let pts: Vec<Pos2> = if o.route == 1 {
        let u = axis(raw[1] - raw[0]);
        let side = |i: usize| match tgt[i] {
            Some((r, _, b)) if !b.precise => {
                let out = u * (r.size() * 0.5 + Vec2::splat(GAP));
                if i == 0 {
                    r.center() + out
                } else {
                    r.center() - out
                }
            }
            _ => raw[i],
        };
        sample(&s_curve(side(0), side(1), u), CURVE_SEGMENTS)
    } else {
        let end = |i: usize| match tgt[i] {
            Some((r, k, b)) if !b.precise => clip(r, k, raw[1 - i], GAP).unwrap_or(raw[i]),
            _ => raw[i],
        };
        vec![end(0), end(1)]
    };
    let old = o.path();
    let same = old.len() == pts.len() && old.iter().zip(&pts).all(|(a, b)| a.distance(*b) < 0.01);
    if !same && pts.iter().all(|p| p.is_finite()) {
        o.set_path(&pts);
    }
    !same || o.binds != before
}
/// Keep every bound arrow on its items. Cheap when nothing is bound. Returns true on change.
/// Boxes and kinds of the items arrows can attach to, for `reroute`.
pub(crate) fn boxes(items: &[Item]) -> HashMap<u64, (Rect, usize)> {
    items.iter().filter(|o| bindable(o)).map(|o| (o.id, (o.rect(), o.kind))).collect()
}
pub(crate) fn settle(items: &mut [Item]) -> bool {
    let bound = |o: &Item| o.kind == ARROW && o.binds.iter().any(Option::is_some);
    if !items.iter().any(bound) {
        return false;
    }
    let boxes = boxes(items);
    let mut changed = false;
    for o in items.iter_mut().filter(|o| bound(o)) {
        changed |= reroute(o, &|id| boxes.get(&id).copied());
    }
    changed
}
/// Point halfway along a path, by length.
pub(crate) fn path_mid(path: &[Pos2]) -> Pos2 {
    let total: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total * 0.5;
    for w in path.windows(2) {
        let d = w[0].distance(w[1]);
        if d >= left && d > 0. {
            return w[0] + (w[1] - w[0]) * (left / d);
        }
        left -= d;
    }
    path.first().copied().unwrap_or_default()
}
/// Unit direction arriving at the last point (or the first, `end` false), measured over
/// roughly `back` units of path so arrowheads sit straight on curves.
pub(crate) fn arrival(path: &[Pos2], end: bool, back: f32) -> Vec2 {
    let n = path.len();
    if n < 2 {
        return Vec2::X;
    }
    let at = |i: usize| if end { path[n - 1 - i] } else { path[i] };
    let tip = at(0);
    let mut walked = 0.;
    let mut from = at(1);
    for i in 1..n {
        walked += at(i - 1).distance(at(i));
        from = at(i);
        if walked >= back {
            break;
        }
    }
    let d = tip - from;
    if d.length() > 1e-4 {
        d.normalized()
    } else {
        Vec2::X
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(id: u64, x: f32, y: f32, w: f32, h: f32) -> Item {
        let mut o = Item::new(id, RECT, x, y, String::new());
        (o.w, o.h) = (w, h);
        o
    }
    fn bound(id: u64, a: u64, b: u64) -> Item {
        let mut arrow = Item::new(id, ARROW, 0., 0., String::new());
        arrow.set_ends(pos2(0., 0.), pos2(10., 0.));
        arrow.binds = [a, b].map(|to| Some(Bind { to, at: [0.5, 0.5], precise: false }));
        arrow
    }
    #[test]
    fn link_curve_matches_the_old_formula_and_hits() {
        let (a, b) = (rr(0., 0., 100., 60.), rr(300., 140., 120., 80.));
        // The previous canvas/flow formula, kept here as the reference.
        let old = |t: f32| {
            let u = vec2(1., 0.);
            let s = a.center() + u * a.size() * 0.5;
            let e = b.center() - u * b.size() * 0.5;
            let d = u * (e.distance(s) * 0.42);
            s + (e - s) * t * t * (3. - 2. * t) + d * 3. * t * (1. - t) * (1. - 2. * t)
        };
        for i in 0..=10 {
            let t = i as f32 / 10.;
            assert!((curve(a, b, t) - old(t)).length() < 1e-3);
        }
        let rects = HashMap::from([(1, a), (2, b)]);
        let mid = curve(a, b, 0.5);
        assert_eq!(link_hit(&[(1, 2)], &rects, mid + vec2(0., 3.), 6.), Some((1, 2)));
        assert_eq!(link_hit(&[(1, 2)], &rects, mid + vec2(0., 40.), 6.), None);
    }
    #[test]
    fn bound_arrows_follow_and_unbind() {
        let mut items = vec![rect(1, 0., 0., 100., 100.), rect(2, 400., 0., 100., 100.), bound(3, 1, 2)];
        assert!(settle(&mut items));
        let [s, e] = items[2].ends();
        assert!((s - pos2(100. + GAP, 50.)).length() < 0.01, "{s:?}");
        assert!((e - pos2(400. - GAP, 50.)).length() < 0.01, "{e:?}");
        assert!(!settle(&mut items), "settled");
        // Move the second box down: the arrow follows, aiming center to center.
        items[1].y = 300.;
        assert!(settle(&mut items));
        let [s, e] = items[2].ends();
        assert!(s.x > 100. && s.y > 50. && e.x < 400. && e.y > 300.);
        assert!(((e - s).angle() - (pos2(450., 350.) - pos2(50., 50.)).angle()).abs() < 1e-3);
        // Curved: leaves the right side and enters the left side, perpendicular.
        items[2].route = 1;
        settle(&mut items);
        let path = items[2].path();
        assert_eq!(path.len(), CURVE_SEGMENTS + 1);
        assert!((path[0] - pos2(100. + GAP, 50.)).length() < 0.01);
        assert!((path[CURVE_SEGMENTS] - pos2(400. - GAP, 350.)).length() < 0.01);
        // A precise end sits on its anchor.
        items[2].route = 0;
        items[2].binds[1] = Some(Bind { to: 2, at: [0.25, 0.75], precise: true });
        settle(&mut items);
        assert!((items[2].ends()[1] - pos2(425., 375.)).length() < 0.01);
        // Deleting a target leaves a free end where it was.
        let last = items[2].ends()[1];
        items.remove(1);
        assert!(settle(&mut items));
        assert_eq!(items[1].binds[1], None);
        assert!(items[1].binds[0].is_some());
        assert!((items[1].ends()[1] - last).length() < 0.01);
    }
    #[test]
    fn targets_and_anchors() {
        let mut ell = Item::new(2, ELLIPSE, 200., 0., String::new());
        (ell.w, ell.h) = (100., 100.);
        let items = vec![rect(1, 0., 0., 100., 100.), ell, bound(3, 1, 2)];
        assert_eq!(target(&items, pos2(50., 50.), 3, 4.), Some(1));
        assert_eq!(target(&items, pos2(103., 50.), 3, 4.), Some(1), "just outside counts");
        assert_eq!(target(&items, pos2(203., 3.), 3, 4.), None, "outside the ellipse, inside its box");
        assert_eq!(target(&items, pos2(250., 50.), 2, 4.), None, "never itself");
        let b = bind_at(&items[0], pos2(25., 75.), true, 6.);
        assert_eq!((b.at, b.precise), ([0.25, 0.75], true));
        assert_eq!(bind_at(&items[0], pos2(52., 48.), true, 6.).at, [0.5, 0.5], "snaps to the center");
        assert_eq!(bind_at(&items[0], pos2(25., 75.), false, 6.).at, [0.5, 0.5]);
        let mut both = [Some(bind_at(&items[0], pos2(1., 1.), false, 6.)); 2];
        tidy(&mut both, 1);
        assert!(!both[0].unwrap().precise && both[1].unwrap().precise);
    }
    #[test]
    fn labels_live_on_the_link_source() {
        let mut items = vec![rect(1, 0., 0., 10., 10.), rect(2, 50., 0., 10., 10.)];
        assert!(set_label(&mut items, (1, 2), "  context "));
        assert_eq!(label_of(&items, (1, 2)), Some("context"));
        assert!(!set_label(&mut items, (1, 2), "context"));
        assert!(!prune_labels(&mut items, &[(1, 2)]));
        assert!(prune_labels(&mut items, &[]));
        assert_eq!(label_of(&items, (1, 2)), None);
        let mid = path_mid(&[pos2(0., 0.), pos2(10., 0.), pos2(10., 30.)]);
        assert!((mid - pos2(10., 10.)).length() < 1e-4);
        let d = arrival(&[pos2(0., 0.), pos2(10., 0.), pos2(10., 30.)], true, 5.);
        assert!((d - vec2(0., 1.)).length() < 1e-4);
    }
    #[test]
    fn new_fields_persist_and_old_boards_load() {
        // Unbound, unlocked, unlabeled items save exactly as before.
        let plain = serde_json::to_string(&rect(1, 0., 0., 10., 10.)).unwrap();
        for key in ["binds", "route", "locked", "link_labels"] {
            assert!(!plain.contains(key), "{key} in {plain}");
        }
        let mut o = bound(3, 1, 2);
        o.route = 1;
        o.locked = true;
        o.binds[1] = Some(Bind { to: 2, at: [0.25, 0.75], precise: true });
        o.link_labels = vec![(9, "uses".into())];
        let back: Item = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(back, o);
        // A binding saved without an anchor binds to the middle.
        let mut v = serde_json::to_value(&o).unwrap();
        v["binds"][0] = serde_json::json!({ "to": 1 });
        let back: Item = serde_json::from_value(v).unwrap();
        assert_eq!(back.binds[0], Some(Bind { to: 1, at: [0.5, 0.5], precise: false }));
    }
}
