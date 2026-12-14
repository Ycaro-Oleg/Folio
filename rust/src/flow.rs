//! Communication visibility: handoff records, particles that travel along links when context
//! or a message moves, the arrival glow on the receiving agent, the review highlight for agent
//! edits and the handoff history popover in the agent header.
use super::*;
use crate::crew::{provider_color, unix_now, Crew};

/// Handoff kinds. Context is linked board content sent to the agent (or, when outgoing, an
/// agent board edit); the others are agent-to-agent exchanges over a link.
pub const CONTEXT: u8 = 0;
/// The agent read a linked agent's screen.
pub const READ: u8 = 2;
/// A message between two linked agents, approved by the user.
pub const MESSAGE: u8 = 3;

/// One exchange between the board and an agent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Handoff {
    /// The terminal item that received context or edited the board.
    pub agent: u64,
    /// False: linked context sent to the agent. True: the agent edited the board.
    #[serde(default)]
    pub outgoing: bool,
    /// Unix seconds.
    pub at: u64,
    pub sources: Vec<u64>,
    /// Captions of the sources at the time, so history survives deletions.
    #[serde(default)]
    pub names: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub task: String,
    /// [`CONTEXT`], [`READ`] or [`MESSAGE`].
    #[serde(default)]
    pub kind: u8,
}
/// A particle path between two items.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: u64,
    pub to: u64,
    /// The stored link the particles ride, or None for a direct agent edit path.
    pub link: Option<(u64, u64)>,
    pub delay: f32,
}
/// An animation of context moving between items.
#[derive(Clone, Debug)]
pub struct Flow {
    pub edges: Vec<Edge>,
    pub start: f64,
    pub agent: u64,
    pub outgoing: bool,
    /// Particle color; None uses the context spark or the agent's provider color.
    pub color: Option<Color32>,
}
/// Seconds one particle takes to travel a link.
const TRAVEL: f32 = 0.62;
/// Delay between successive hops on multi-link paths.
const HOP: f32 = 0.26;
/// Seconds the arrival glow lasts.
const GLOW: f32 = 0.45;
/// Context particles: a warm amber that reads on Paper and Night paper alike.
fn spark() -> Color32 {
    if t().dark {
        Color32::from_rgb(236, 176, 74)
    } else {
        Color32::from_rgb(222, 150, 38)
    }
}
impl Flow {
    fn length(&self) -> f32 {
        self.edges.iter().map(|e| e.delay).fold(0., f32::max) + TRAVEL + GLOW
    }
}
/// Paths context takes to reach `agent`, mirroring `Book::connected`: content items are
/// traversed, other terminals contribute only through a direct link into this agent.
pub fn context_edges(book: &Book, agent: u64) -> Vec<Edge> {
    let kinds: HashMap<_, _> = book.items.iter().map(|i| (i.id, i.kind)).collect();
    let mut depth = HashMap::from([(agent, 0usize)]);
    let mut todo = std::collections::VecDeque::from([agent]);
    let mut found: Vec<(u64, u64, (u64, u64), usize)> = vec![];
    while let Some(n) = todo.pop_front() {
        for &(a, c) in &book.links {
            let other = if a == n {
                c
            } else if c == n {
                a
            } else {
                continue;
            };
            let Some(&k) = kinds.get(&other) else { continue };
            if depth.contains_key(&other) {
                continue;
            }
            let d = depth[&n] + 1;
            if k < SKETCH {
                if n == agent && c == agent {
                    depth.insert(other, d);
                    found.push((other, n, (a, c), d));
                }
                continue;
            }
            depth.insert(other, d);
            found.push((other, n, (a, c), d));
            todo.push_back(other);
        }
    }
    let deepest = found.iter().map(|f| f.3).max().unwrap_or(1);
    found
        .into_iter()
        .map(|(from, to, link, d)| Edge {
            from,
            to,
            link: Some(link),
            delay: (deepest - d) as f32 * HOP,
        })
        .collect()
}
/// Starts the particle animation for context sent to `agent`.
pub fn start_context(crew: &mut Crew, book: &Book, agent: u64, time: f64) {
    let edges = context_edges(book, agent);
    if !edges.is_empty() {
        crew.flows.push(Flow { edges, start: time, agent, outgoing: false, color: None });
    }
}
/// Records a context handoff to `agent` and animates it along the links.
pub fn context_sent(crew: &mut Crew, book: &Book, agent: u64, task: &str, time: f64) {
    let ids = book.connected(agent);
    let mut counts: Vec<(usize, &str, &str)> = vec![
        (0, "note", "notes"),
        (0, "image", "images"),
        (0, "sketch", "sketches"),
        (0, "terminal screen", "terminal screens"),
    ];
    let mut names = vec![];
    for id in &ids {
        let Some(o) = book.items.iter().find(|o| o.id == *id) else { continue };
        let slot = match o.kind {
            NOTE => 0,
            IMAGE => 1,
            SKETCH => 2,
            _ => 3,
        };
        counts[slot].0 += 1;
        names.push(library::short(&o.caption(), 28));
    }
    let summary = counts
        .iter()
        .filter(|c| c.0 > 0)
        .map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many }))
        .collect::<Vec<_>>()
        .join(" · ");
    crew.record(Handoff {
        agent,
        outgoing: false,
        at: unix_now(),
        sources: ids,
        names,
        summary,
        task: library::short(task.trim(), 160),
        kind: CONTEXT,
    });
    start_context(crew, book, agent, time);
}
/// Records an agent board edit and sends particles from the agent to what it touched.
pub fn board_edited(crew: &mut Crew, agent: u64, touched: &[u64], summary: String, time: f64) {
    let edges: Vec<Edge> = touched
        .iter()
        .filter(|&&id| id != agent)
        .take(24)
        .enumerate()
        .map(|(i, &id)| Edge {
            from: agent,
            to: id,
            link: None,
            delay: (i as f32 * 0.05).min(0.3),
        })
        .collect();
    crew.record(Handoff {
        agent,
        outgoing: true,
        at: unix_now(),
        sources: touched.to_vec(),
        names: vec![],
        summary,
        task: String::new(),
        kind: CONTEXT,
    });
    if !edges.is_empty() {
        crew.flows.push(Flow { edges, start: time, agent, outgoing: true, color: None });
    }
}
/// The link curve drawn by `canvas::connect`, sampled at `t` in 0..=1 from `a` to `b`.
/// Keep in step with that function so particles ride the visible line.
pub fn curve(a: Rect, b: Rect, t: f32) -> Pos2 {
    let delta = b.center() - a.center();
    let u = if delta.x.abs() > delta.y.abs() {
        vec2(delta.x.signum(), 0.)
    } else {
        vec2(0., delta.y.signum())
    };
    let s = a.center() + u * a.size() * 0.5;
    let e = b.center() - u * b.size() * 0.5;
    let d = u * (e.distance(s) * 0.42);
    s + (e - s) * t * t * (3. - 2. * t) + d * 3. * t * (1. - t) * (1. - 2. * t)
}
fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}
/// Point on an edge's path at progress `u`, travelling from `from` to `to`.
fn along(e: &Edge, rects: &HashMap<u64, Rect>, u: f32) -> Option<Pos2> {
    let (&ra, &rb) = (rects.get(&e.from)?, rects.get(&e.to)?);
    Some(match e.link {
        Some((a, _)) if a == e.from => curve(ra, rb, u),
        Some(_) => curve(rb, ra, 1. - u),
        None => curve(ra, rb, u),
    })
}
/// Draws flows, arrival glows and review highlights above the items. Call after items.
pub fn overlay(p: &Painter, crew: &mut Crew, rects: &HashMap<u64, Rect>, kinds: &HashMap<u64, usize>, z: f32, now: f64) {
    let calm = motion::reduced_motion(p.ctx());
    let spark = spark();
    let center = t().raised;
    crate::relay::link_badges(p, crew, rects, z);
    // Particles keep a readable size when the board is zoomed out.
    let dot = z.max(0.7);
    crew.flows.retain(|f| crew.freeze.is_some() || ((now - f.start) as f32) < f.length() + 0.1);
    let mut animating = false;
    for f in &crew.flows {
        let elapsed = crew.freeze.unwrap_or(now - f.start) as f32;
        let tint = f.color.unwrap_or(if f.outgoing {
            provider_color(kinds.get(&f.agent).copied().unwrap_or(0).min(3))
        } else {
            spark
        });
        for e in &f.edges {
            let local = (elapsed - e.delay) / TRAVEL;
            if calm {
                // Reduced motion: light the whole path briefly instead of moving particles.
                if elapsed < f.length() {
                    let pts: Vec<Pos2> = (0..=24).filter_map(|i| along(e, rects, i as f32 / 24.)).collect();
                    p.add(Shape::line(pts, (4. * z, tint.gamma_multiply(0.55))));
                    if crew.freeze.is_none() {
                        // One repaint when the path should go dark again.
                        p.ctx().request_repaint_after(std::time::Duration::from_secs_f32(f.length() - elapsed + 0.05));
                    }
                }
                continue;
            }
            if !(0. ..=1.15).contains(&local) {
                continue;
            }
            animating = true;
            let u = ease(local.min(1.));
            // The lit wire behind the comet shows where the context came from.
            let tail = (u - 0.38).max(0.);
            let steps = 14;
            let pts: Vec<Pos2> = (0..=steps)
                .filter_map(|i| along(e, rects, tail + (u - tail) * i as f32 / steps as f32))
                .collect();
            for (i, w) in pts.windows(2).enumerate() {
                let a = (i as f32 + 1.) / steps as f32;
                p.line_segment([w[0], w[1]], ((2. + 3.2 * a) * dot, tint.gamma_multiply(0.18 + 0.7 * a)));
            }
            if local <= 1. {
                for (lag, r) in [(0., 6.), (0.09, 4.), (0.17, 2.8)] {
                    if let Some(at) = along(e, rects, ease((local - lag / TRAVEL * 0.6).max(0.))) {
                        p.circle_filled(at, (r + 5.) * dot, tint.gamma_multiply(0.18));
                        p.circle_filled(at, r * dot, tint);
                        if lag == 0. {
                            p.circle_filled(at, r * 0.42 * dot, center);
                        }
                    }
                }
            }
        }
        // Glow around the receiving pane as the last particles land.
        let land = f.length() - GLOW;
        let g = (elapsed - land) / GLOW;
        if !f.outgoing && (0. ..1.).contains(&g) && !calm {
            if let Some(r) = rects.get(&f.agent) {
                animating = true;
                for i in 0..3 {
                    let spread = (2. + g * 10. + i as f32 * 3.) * z;
                    p.rect_stroke(r.expand(spread), 16. * z, (2. * z, tint.gamma_multiply((1. - g) * (0.5 - i as f32 * 0.14))), StrokeKind::Outside);
                }
            }
        }
    }
    if let Some((ids, start)) = &crew.highlight {
        let t = (now - start) as f32;
        if t > 2.6 {
            crew.highlight = None;
        } else {
            let a = if calm { 1. } else { (1. - ((t - 2.).max(0.) / 0.6)).clamp(0., 1.) * (0.75 + 0.25 * (t * 6.).sin().abs()) };
            for id in ids {
                if let Some(r) = rects.get(id) {
                    p.rect_stroke(r.expand(5. * z), 16. * z, (2.5 * z, spark.gamma_multiply(a)), StrokeKind::Outside);
                }
            }
            animating = true;
        }
    }
    if animating && crew.freeze.is_none() {
        p.ctx().request_repaint();
    }
}
/// Local wall-clock time as HH:MM, from the current offset between local and UTC time.
pub fn clock(unix: u64) -> String {
    use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::{GetLocalTime, GetSystemTime}};
    let minutes = |t: &SYSTEMTIME| t.wDay as i64 * 1440 + t.wHour as i64 * 60 + t.wMinute as i64;
    // SAFETY: both calls fill the SYSTEMTIME they are given.
    let (local, utc) = unsafe {
        let mut l: SYSTEMTIME = std::mem::zeroed();
        let mut u: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut l);
        GetSystemTime(&mut u);
        (l, u)
    };
    let mut offset = minutes(&local) - minutes(&utc);
    // Month boundaries: the day numbers differ by more than one.
    if offset > 1440 {
        offset -= (offset / 1440) * 1440 - if offset % 1440 > 720 { 1440 } else { 0 };
    }
    if offset < -1440 {
        offset += (-offset / 1440) * 1440;
    }
    let m = ((unix as i64 / 60 + offset) % 1440 + 1440) % 1440;
    format!("{:02}:{:02}", m / 60, m % 60)
}
/// "just now", "4 min ago", "2 h ago", "3 d ago".
pub fn ago(unix: u64) -> String {
    let s = unix_now().saturating_sub(unix);
    match s {
        0..=44 => "just now".into(),
        45..=3599 => format!("{} min ago", (s + 30) / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86_400),
    }
}
/// s shortened with an ellipsis to fit width points in ont.
/// s shortened with an ellipsis to fit width points in font.
pub(crate) fn fit(p: &Painter, s: &str, font: FontId, width: f32) -> String {
    let w = |s: &str| p.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if w(s) <= width {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let t: String = chars[..mid].iter().collect::<String>() + "…";
        if w(&t) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
}
/// Title, route line, icon and tint of one history row.
fn describe(h: &Handoff, name: &str, kind: usize) -> (String, String, &'static str, Color32) {
    let others = if h.names.is_empty() {
        format!("{} items", h.sources.len())
    } else if h.names.len() > 2 {
        format!("{}, {} +{}", h.names[0], h.names[1], h.names.len() - 2)
    } else {
        h.names.join(", ")
    };
    match (h.kind, h.outgoing) {
        (MESSAGE, true) => (h.summary.clone(), format!("{name} → {others}"), "send-horizontal", provider_color(kind)),
        (MESSAGE, false) => (h.summary.clone(), format!("{others} → {name}"), "message-square-text", t().accent),
        (READ, _) => (h.summary.clone(), format!("{others} → {name}"), "eye", t().info),
        (_, true) => (format!("{name} edited the board"), format!("{name} → {}", h.summary), "arrow-up-right", provider_color(kind)),
        _ => (
            format!("Received {}", if h.summary.is_empty() { "context".into() } else { h.summary.clone() }),
            format!("{others} → {name}"),
            "arrow-down-left",
            spark(),
        ),
    }
}
/// The handoff history for one agent, anchored under its header button.
pub fn handoff_popover(ctx: &Context, crew: &mut Crew, agent: u64, name: &str, kind: usize, anchor: Rect) {
    let th = t();
    let width = 356.;
    let list: Vec<Handoff> = crew
        .handoffs
        .iter()
        .rev()
        .filter(|h| h.agent == agent)
        .take(6)
        .cloned()
        .collect();
    let row_h = |h: &Handoff| if h.task.is_empty() { 48. } else { 64. };
    let height = 52. + if list.is_empty() { 92. } else { list.iter().map(row_h).sum::<f32>() + 6. };
    let screen = ctx.screen_rect();
    let mut at = pos2(anchor.right() - width, anchor.bottom() + 8.);
    at.x = at.x.clamp(screen.left() + 8., screen.right() - width - 8.);
    if at.y + height > screen.bottom() - 8. {
        at.y = anchor.top() - 8. - height;
    }
    let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let area = Area::new(Id::new(("handoffs", agent)))
        .order(Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let p = ui.painter();
            elevated(p, rect, 14, th.raised, th.line_soft, 2);
            let head = rect.left_top() + vec2(16., 26.);
            let w = label(p, head, Align2::LEFT_CENTER, "Handoffs", 15., th.ink, true).width();
            text(p, head + vec2(w + 6., 0.), &format!("· {name}"), 14., th.muted, false);
            let all = crew.handoffs.iter().filter(|h| h.agent == agent);
            let out = all.clone().filter(|h| h.outgoing).count();
            let legend = format!("{} in · {out} out", all.count() - out);
            p.text(rect.right_top() + vec2(-16., 26.), Align2::RIGHT_CENTER, legend, FontId::proportional(12.), th.muted);
            p.line_segment([rect.left_top() + vec2(12., 46.), rect.right_top() + vec2(-12., 46.)], (1., th.line_soft));
            if list.is_empty() {
                let c = rect.center_top() + vec2(0., 52. + 46.);
                icon(p, c - vec2(0., 18.), "history", 20., th.faint);
                p.text(c + vec2(0., 8.), Align2::CENTER_CENTER, "No handoffs yet", font(14., true), th.ink);
                p.text(
                    c + vec2(0., 28.),
                    Align2::CENTER_CENTER,
                    "Link notes, sketches, images or agents here.",
                    FontId::proportional(12.5),
                    th.muted,
                );
            }
            let mut y = 52.;
            for (i, h) in list.iter().enumerate() {
                let row = Rect::from_min_size(rect.left_top() + vec2(8., y), vec2(width - 16., row_h(h) - 4.));
                y += row_h(h);
                if i > 0 {
                    p.line_segment([row.left_top() + vec2(8., -2.), row.right_top() + vec2(-8., -2.)], (1., th.line_soft));
                }
                let (title, route, glyph, tint) = describe(h, name, kind.min(3));
                let badge = row.left_top() + vec2(20., 20.);
                p.circle_filled(badge, 13., fade(tint, 0.16));
                icon(p, badge, glyph, 15., tint);
                let x = row.left() + 42.;
                let when = format!("{} · {}", clock(h.at), ago(h.at));
                let when_w = measure(ctx, &when, 11.5, false);
                let room = row.right() - 8. - when_w - x - 10.;
                text(p, pos2(x, row.top() + 13.), &fit(p, &title, font(13., true), room), 13., th.ink, true);
                p.text(pos2(row.right() - 8., row.top() + 13.), Align2::RIGHT_CENTER, &when, FontId::proportional(11.5), th.muted);
                let line = row.right() - 8. - x;
                text(p, pos2(x, row.top() + 32.), &fit(p, &route, FontId::proportional(12.), line), 12., mix(th.ink, th.muted, 0.35), false);
                if !h.task.is_empty() {
                    let task = format!("\u{201c}{}\u{201d}", h.task);
                    text(p, pos2(x, row.top() + 49.), &fit(p, &task, FontId::proportional(12.), line), 12., th.muted, false);
                }
            }
            rect
        });
    let pointer = ctx.pointer_latest_pos().unwrap_or_default();
    let inside = area.inner.contains(pointer) || anchor.contains(pointer);
    if esc || (ctx.input(|i| i.pointer.any_pressed()) && !inside) {
        crew.popover = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn book(links: Vec<(u64, u64)>) -> Book {
        let mut b = Book::default();
        b.items = vec![
            Item::new(1, NOTE, 0., 0., String::new()),
            Item::new(2, SKETCH, 0., 0., String::new()),
            Item::new(3, NOTE, 0., 0., String::new()),
            Item::new(4, 0, 0., 0., String::new()),
            Item::new(5, 1, 0., 0., String::new()),
            Item::new(6, 2, 0., 0., String::new()),
        ];
        b.links = links;
        b
    }
    #[test]
    fn particles_follow_links_toward_the_agent() {
        // 3 → 1 → agent 5, 2 → agent 5, terminal 4 → 5 directly, terminal 6 is a boundary.
        let b = book(vec![(3, 1), (1, 5), (2, 5), (4, 5), (6, 3)]);
        let edges = context_edges(&b, 5);
        let hop = |f, t| edges.iter().find(|e| e.from == f && e.to == t).cloned();
        assert_eq!(hop(1, 5).unwrap().link, Some((1, 5)));
        assert_eq!(hop(2, 5).unwrap().link, Some((2, 5)));
        assert_eq!(hop(3, 1).unwrap().link, Some((3, 1)));
        assert!(hop(4, 5).is_some());
        assert!(edges.iter().all(|e| e.from != 6), "other terminals are not traversed");
        // Far sources leave first so everything lands together.
        assert!(hop(3, 1).unwrap().delay < hop(1, 5).unwrap().delay);
        assert_eq!(edges.len(), 4);
        // A link stored against the travel direction is walked backwards.
        let r = HashMap::from([(1, rr(0., 0., 100., 100.)), (5, rr(300., 0., 100., 100.))]);
        let back = Edge { from: 5, to: 1, link: Some((1, 5)), delay: 0. };
        assert!((along(&back, &r, 0.).unwrap() - pos2(300., 50.)).length() < 0.01);
        assert!((along(&back, &r, 1.).unwrap() - pos2(100., 50.)).length() < 0.01);
        let mut crew = Crew::default();
        context_sent(&mut crew, &b, 5, "Build it", 1.);
        assert_eq!(crew.handoffs[0].summary, "2 notes · 1 sketch · 1 terminal screen");
        assert_eq!(crew.flows.len(), 1);
        board_edited(&mut crew, 5, &[1, 2, 5], "1 note moved".into(), 2.);
        assert_eq!(crew.flows[1].edges.len(), 2);
        assert!(crew.handoffs[1].outgoing);
        assert_eq!(clock(0).len(), 5);
    }
}
