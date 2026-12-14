//! Motion: easing curves, the reduced-motion flag and whole-layer reveal effects.
//!
//! Durations stay between 90 and 220 ms. Everything here is interruptible (it animates from the
//! current value) and collapses to the end state when [`reduced_motion`] is on.
use super::*;
use eframe::egui::epaint::{emath::TSTransform, shape_transform::adjust_colors, ClippedShape};
use eframe::egui::layers::ShapeIdx;

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(3)
}
pub fn ease_in_cubic(t: f32) -> f32 {
    t.clamp(0., 1.).powi(3)
}
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}
/// Ease-out with a small overshoot, for things that "land" (pills, badges).
#[allow(dead_code)]
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let c1 = 1.25;
    let c3 = c1 + 1.;
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

const KEY: &str = "folio-reduced-motion";
/// True when animations should jump to their end state.
/// Set once per frame by the app from Settings and the Windows "Animation effects" option.
pub fn reduced_motion(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::new(KEY))).unwrap_or(false)
}
pub fn set_reduced_motion(ctx: &Context, on: bool) {
    let old = ctx.data(|d| d.get_temp::<bool>(Id::new(KEY)));
    if old != Some(on) {
        ctx.data_mut(|d| d.insert_temp(Id::new(KEY), on));
        ctx.style_mut(|s| s.animation_time = if on { 0. } else { 1. / 12. });
    }
}
/// Reads the Windows "Show animations in Windows" setting (SPI_GETCLIENTAREAANIMATION).
pub fn system_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut enabled: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into the pointed-to i32.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            &mut enabled as *mut i32 as *mut core::ffi::c_void,
            0,
        )
    };
    ok != 0 && enabled == 0
}

/// Eased 0..1 progress toward `on` (ease-out both ways). Instant under reduced motion.
pub fn fade(ctx: &Context, id: Id, on: bool, secs: f32) -> f32 {
    let secs = if reduced_motion(ctx) { 0. } else { secs };
    ctx.animate_bool_with_time_and_easing(id, on, secs, ease_out_cubic)
}
/// Linear 0..1 progress toward `on`. Instant under reduced motion.
#[allow(dead_code)]
pub fn linear(ctx: &Context, id: Id, on: bool, secs: f32) -> f32 {
    let secs = if reduced_motion(ctx) { 0. } else { secs };
    ctx.animate_bool_with_time(id, on, secs)
}
/// Moves a value toward `target` with an ease-out curve, restarting from the current
/// position when the target changes mid-flight.
pub fn glide(ctx: &Context, id: Id, target: f32, secs: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    if reduced_motion(ctx) || secs <= 0. {
        ctx.data_mut(|d| d.insert_temp(id, [target as f64, target as f64, now]));
        return target;
    }
    let at = |s: [f64; 3]| {
        let k = ((now - s[2]) / secs as f64).clamp(0., 1.) as f32;
        (lerp(s[0] as f32, s[1] as f32, ease_out_cubic(k)), k)
    };
    let mut state = ctx
        .data(|d| d.get_temp::<[f64; 3]>(id))
        .unwrap_or([target as f64, target as f64, now - secs as f64]);
    if state[1] as f32 != target {
        let (current, _) = at(state);
        state = [current as f64, target as f64, now];
        ctx.data_mut(|d| d.insert_temp(id, state));
    } else if ctx.data(|d| d.get_temp::<[f64; 3]>(id)).is_none() {
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
    let (v, k) = at(state);
    if k < 1. {
        ctx.request_repaint();
    }
    v
}

/// Scale around `center` plus an offset, as a layer transform.
pub fn pop(center: Pos2, scale: f32, offset: Vec2) -> TSTransform {
    TSTransform::new(center.to_vec2() * (1. - scale) + offset, scale)
}
fn tint(shape: &mut epaint::Shape, k: f32) {
    adjust_colors(shape, move |c| {
        if *c != Color32::PLACEHOLDER {
            *c = c.gamma_multiply(k)
        }
    });
}
/// Multiplies the opacity of everything painted on `layer` so far this frame.
pub fn fade_layer(ctx: &Context, layer: LayerId, opacity: f32) {
    if opacity >= 0.999 {
        return;
    }
    let k = opacity.max(0.);
    ctx.graphics_mut(|g| {
        if let Some(list) = g.get_mut(layer) {
            let n = list.all_entries().len();
            for i in 0..n {
                list.mutate_shape(ShapeIdx(i), |cs| tint(&mut cs.shape, k));
            }
        }
    });
}
/// Transforms everything painted on `layer` so far this frame (visual only).
pub fn transform_layer(ctx: &Context, layer: LayerId, tf: TSTransform) {
    ctx.transform_layer_shapes(layer, tf);
}
/// Copies the shapes of some layers, to replay them while a closed overlay fades out.
pub fn snapshot(ctx: &Context, layers: &[LayerId]) -> Vec<ClippedShape> {
    ctx.graphics(|g| {
        layers
            .iter()
            .filter_map(|l| g.get(*l))
            .flat_map(|l| l.all_entries().cloned())
            .collect()
    })
}
/// Replays a snapshot on `layer` with an opacity and transform.
pub fn paint_ghost(ctx: &Context, layer: LayerId, shapes: &[ClippedShape], opacity: f32, tf: TSTransform) {
    let k = opacity.clamp(0., 1.);
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        for cs in shapes {
            let mut shape = cs.shape.clone();
            tint(&mut shape, k);
            shape.transform(tf);
            list.add(tf.mul_rect(cs.clip_rect), shape);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn easing_endpoints_and_shape() {
        for f in [ease_out_cubic, ease_in_cubic, ease_in_out_cubic, ease_out_back] {
            assert!(f(0.).abs() < 1e-5);
            assert!((f(1.) - 1.).abs() < 1e-5);
            assert!((f(-3.)).abs() < 1e-5 && (f(7.) - 1.).abs() < 1e-5, "inputs are clamped");
        }
        // Ease-out is ahead of linear early on, ease-in behind.
        assert!(ease_out_cubic(0.25) > 0.25 && ease_in_cubic(0.25) < 0.25);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-5);
        // Back overshoots slightly then settles.
        assert!((0..100).map(|i| ease_out_back(i as f32 / 100.)).any(|v| v > 1.0));
        let mut last = 0.;
        for i in 0..=100 {
            let v = ease_out_cubic(i as f32 / 100.);
            assert!(v >= last);
            last = v;
        }
        assert_eq!(lerp(2., 4., 0.5), 3.);
    }
    #[test]
    fn reduced_motion_snaps() {
        let ctx = Context::default();
        let mut values = vec![];
        for frame in 0..4 {
            let _ = ctx.run(RawInput::default(), |ctx| {
                set_reduced_motion(ctx, true);
                values.push(fade(ctx, Id::new("x"), frame > 0, 0.2));
                values.push(glide(ctx, Id::new("g"), frame as f32 * 10., 0.2));
            });
        }
        assert_eq!(values, vec![0., 0., 1., 10., 1., 20., 1., 30.]);
        let mut animated = vec![];
        let ctx = Context::default();
        for frame in 0..30 {
            let _ = ctx.run(RawInput::default(), |ctx| {
                animated.push(glide(ctx, Id::new("g"), if frame == 0 { 0. } else { 100. }, 0.2));
            });
        }
        assert_eq!(animated[1], 0., "a new target starts from the current value");
        assert!(animated[2] > 0. && animated[2] < 100., "{animated:?}");
        assert!(animated[3] > animated[2]);
        assert_eq!(*animated.last().unwrap(), 100., "settles on the target");
    }
}
