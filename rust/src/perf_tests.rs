//! Frame-time measurement on a large board. Ignored by default because timings depend on the
//! machine; run it with
//! `./rust/cargo.ps1 test --release --locked large_board_frame_time -- --ignored --nocapture`.
//! Each frame runs the board UI and tessellates its output, which is the CPU work of a real
//! frame minus the GPU upload.
use super::*;
use std::time::{Duration, Instant};

/// A board with `n` of each common kind spread over a grid, and links between neighbours.
fn big_board(n: usize) -> (Vec<Item>, Vec<(u64, u64)>) {
    let mut items = Vec::new();
    let mut id = 1;
    let cols = 40;
    let mut place = |kind: usize, i: usize| {
        let (cx, cy) = ((i % cols) as f32 * 320., (i / cols) as f32 * 280.);
        let o = Item::new(id, kind, cx, cy, String::new());
        id += 1;
        o
    };
    let mut slot = 0;
    for i in 0..n {
        let mut o = place(NOTE, slot);
        o.body = format!("Note {i}: keep the checkout summary visible while paying, then ship behind a flag.");
        items.push(o);
        slot += 1;
        let mut r = place(RECT, slot);
        r.label = format!("Step {i}");
        r.fill = (i % 3) as u8;
        items.push(r);
        slot += 1;
        items.push(place(ELLIPSE, slot));
        slot += 1;
        let mut d = place(DRAWING, slot);
        d.w = 220.;
        d.h = 160.;
        for s in 0..3 {
            let pts = (0..80)
                .map(|k| {
                    let t = k as f32 / 79.;
                    [PAD + t * 190., PAD + 60. + (t * 9. + s as f32).sin() * 40.]
                })
                .collect();
            d.push_stroke(pts, model::Pen { color: s as u8, size: 1, marker: s == 2 });
        }
        items.push(d);
        slot += 1;
        let mut a = place(ARROW, slot);
        a.w = 200.;
        a.h = 2. * PAD;
        a.lines = vec![vec![[PAD, PAD], [PAD + 172., PAD]]];
        items.push(a);
        slot += 1;
        let mut t = place(TEXT, slot);
        t.body = format!("Label {i}");
        t.w = 90.;
        items.push(t);
        slot += 1;
    }
    let notes: Vec<u64> = items.iter().filter(|o| o.kind == NOTE).map(|o| o.id).collect();
    let rects: Vec<u64> = items.iter().filter(|o| o.kind == RECT).map(|o| o.id).collect();
    let links = notes.iter().zip(&rects).map(|(a, b)| (*a, *b)).collect();
    (items, links)
}

/// Average and worst CPU time of `frames` frames, panning a little each frame.
fn measure(ctx: &Context, app: &mut App, r: Rect, frames: usize) -> (Duration, Duration) {
    let (mut total, mut worst) = (Duration::ZERO, Duration::ZERO);
    for i in 0..frames {
        app.pan += vec2(if i % 2 == 0 { 3. } else { -3. }, 1.);
        let start = Instant::now();
        let out = ctx.run(RawInput { screen_rect: Some(r), ..Default::default() }, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| app.board(ui, r, ctx));
        });
        let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
        let took = start.elapsed();
        total += took;
        worst = worst.max(took);
    }
    (total / frames as u32, worst)
}

#[test]
#[ignore]
fn large_board_frame_time() {
    let ctx = Context::default();
    let r = rr(0., 0., 1600., 1000.);
    for n in [50, 200, 500] {
        let mut app = crate::test_app(&ctx);
        app.data.library.hidden = true;
        let (items, links) = big_board(n);
        let count = items.len();
        app.data.items = items;
        app.data.links = links;
        // The first frame frames the whole board (zoom stops at its minimum on big boards).
        app.fit(r);
        let _ = measure(&ctx, &mut app, r, 5);
        let (avg, worst) = measure(&ctx, &mut app, r, 40);
        let overview = app.z;
        app.zoom_to(1.);
        app.pan = Vec2::ZERO;
        let _ = measure(&ctx, &mut app, r, 5);
        let (close_avg, close_worst) = measure(&ctx, &mut app, r, 40);
        eprintln!(
            "{count:>5} items, {} links | overview z={overview:.2}: avg {:.1} ms, worst {:.1} ms | 100%: avg {:.1} ms, worst {:.1} ms",
            app.data.links.len(),
            avg.as_secs_f64() * 1e3,
            worst.as_secs_f64() * 1e3,
            close_avg.as_secs_f64() * 1e3,
            close_worst.as_secs_f64() * 1e3,
        );
    }
}
