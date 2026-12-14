//! Find on canvas (Ctrl+F): a compact bar at the top of the board that searches the words on
//! every item (note bodies, text items, shape, arrow and link labels, terminal, image and
//! sketch names, frame titles), case-insensitive. Enter and Shift+Enter (or the bar's arrows)
//! cycle through the matches in reading order; the camera glides to each and the current match
//! gets a highlight ring. Escape closes the bar and leaves the view where it is.
use super::*;
use theme::Btn;

/// What a match points at.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Target {
    Item(u64),
    Link(u64, u64),
}
/// One match: what it is, the box to ring and the box the camera frames (board units).
pub(crate) struct Match {
    pub(crate) target: Target,
    pub(crate) ring: Rect,
    pub(crate) view: Rect,
}
#[derive(Default)]
pub(crate) struct Find {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) current: Option<Target>,
    /// The field asks for focus (and selects its text) on the next frame.
    focus: bool,
    /// The field had keyboard focus last frame (Escape then closes the bar).
    pub(crate) focused: bool,
    /// Query the current match was chosen for.
    seen: String,
}
impl Find {
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.focused = false;
    }
}
/// The words find looks at on one item.
fn words(o: &Item) -> Vec<&str> {
    let mut v = vec![];
    if !o.label.is_empty() {
        v.push(o.label.as_str());
    }
    match o.kind {
        k if k < SKETCH => v.push(o.name()),
        NOTE | TEXT | RECT | ELLIPSE | ARROW | IMAGE => v.push(o.body.as_str()),
        _ => {}
    }
    v
}
/// Matches for `query` in reading order.
pub(crate) fn matches(items: &[Item], links: &[(u64, u64)], query: &str) -> Vec<Match> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let hit = |s: &str| s.to_lowercase().contains(&q);
    let mut out = vec![];
    for o in items {
        if words(o).into_iter().any(hit) {
            let r = o.rect();
            let view = if o.kind == FRAME { Rect::from_min_max(r.min - vec2(0., 30.), r.max) } else { r };
            out.push(Match { target: Target::Item(o.id), ring: r, view });
        }
    }
    let rect = |id: u64| items.iter().find(|o| o.id == id).map(|o| o.rect());
    for &(a, b) in links {
        let (Some(s), Some(ra), Some(rb)) = (links::label_of(items, (a, b)), rect(a), rect(b)) else { continue };
        if hit(s) {
            let mid = links::bezier(&links::link_ctrl(ra, rb), 0.5);
            let ring = Rect::from_center_size(mid, vec2(s.chars().count() as f32 * 7.5 + 24., 24.));
            out.push(Match { target: Target::Link(a, b), ring, view: ra.union(rb) });
        }
    }
    frame::reading_order(out, |m| m.ring)
}

impl App {
    pub(crate) fn open_find(&mut self) {
        self.ed.find.open = true;
        self.ed.find.focus = true;
    }
    /// Ctrl+F opens the bar (from ux_shortcuts, so a focused terminal keeps the key).
    pub(crate) fn find_keys(&mut self, ctx: &Context) {
        if self.ux.overlay_open() {
            return;
        }
        let hit = ctx.input_mut(|i| {
            let n = i.events.len();
            i.events.retain(|e| {
                !matches!(e, Event::Key { key, physical_key, pressed: true, modifiers: m, .. }
                    if (*key == Key::F || *physical_key == Some(Key::F)) && m.command && !m.alt && !m.shift)
            });
            n != i.events.len()
        });
        if hit {
            self.open_find();
        }
    }
    fn find_list(&self) -> Vec<Match> {
        matches(&self.data.items, &self.data.links, &self.ed.find.query)
    }
    /// Glides the camera to a match: zooms out to fit it, in only to a readable zoom.
    fn glide_to(&mut self, r: Rect, view: Rect) {
        let (_, fit) = self.framing(r, view.expand(24.), 1.25);
        let z = fit.min(self.z.max(0.8));
        self.ed.goal = Some((-view.center().to_vec2() * z, z));
    }
    /// Moves to the next (`back` false) or previous match.
    pub(crate) fn find_step(&mut self, r: Rect, back: bool) {
        let list = self.find_list();
        if list.is_empty() {
            return;
        }
        let n = list.len();
        let at = self.ed.find.current.and_then(|c| list.iter().position(|m| m.target == c));
        let i = match (at, back) {
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
            (None, false) => 0,
            (None, true) => n - 1,
        };
        self.ed.find.current = Some(list[i].target);
        self.glide_to(r, list[i].view);
    }
    /// The find bar, top centre of the board (clear of the zoom pill).
    pub(crate) fn find_bar(&mut self, ui: &mut Ui, r: Rect, ctx: &Context) {
        let open = self.ed.find.open;
        let k = motion::fade(ctx, Id::new("find-bar"), open, if open { 0.16 } else { 0.1 });
        if !open {
            self.ed.find.focused = false;
            return;
        }
        let th = t();
        let view = self.viewport(r);
        // Live matches: a new query jumps to its first match.
        let list = self.find_list();
        if self.ed.find.query != self.ed.find.seen {
            self.ed.find.seen = self.ed.find.query.clone();
            self.ed.find.current = None;
            if let Some(m) = list.first() {
                self.ed.find.current = Some(m.target);
                self.glide_to(r, m.view);
            }
        }
        let mut at = self.ed.find.current.and_then(|c| list.iter().position(|m| m.target == c));
        if at.is_none() && !list.is_empty() {
            self.ed.find.current = Some(list[0].target);
            at = Some(0);
        }
        let w = (view.width() - 192.).min(440.);
        let cx = view.center().x.min(view.right() - 160. - w / 2.);
        let bar = Rect::from_center_size(pos2(cx, TOPBAR + 14. + 20. - (1. - k) * 8.), vec2(w, 40.));
        let field_id = Id::new("find-field");
        let mut step = None;
        if ctx.memory(|m| m.has_focus(field_id)) {
            // Enter and Shift+Enter cycle without leaving the field.
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                step = Some(true);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                step = Some(false);
            }
        }
        let mut close = false;
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            ui.set_opacity(k);
            let p = ui.painter().clone();
            elevated(&p, bar, 20, th.surface, th.line_soft, 2);
            icon(&p, bar.left_center() + vec2(19., 0.), "search", 15., th.muted);
            let bx = bar.right() - 6.;
            let x_btn = rr(bx - 28., bar.top() + 6., 28., 28.);
            let down = rr(x_btn.left() - 9. - 28., bar.top() + 6., 28., 28.);
            let up = rr(down.left() - 2. - 28., bar.top() + 6., 28., 28.);
            p.line_segment([pos2(x_btn.left() - 4.5, bar.top() + 11.), pos2(x_btn.left() - 4.5, bar.bottom() - 11.)], (1., th.line_soft));
            let n = list.len();
            let empty = self.ed.find.query.trim().is_empty();
            let count = match at {
                _ if empty => String::new(),
                Some(i) => format!("{} of {n}", i + 1),
                None => "No matches".into(),
            };
            let cw = if count.is_empty() { 0. } else { measure(ui.ctx(), &count, 12.5, false) };
            if !count.is_empty() {
                label(&p, pos2(up.left() - 8., bar.center().y), Align2::RIGHT_CENTER, &count, 12.5, if n == 0 { th.danger } else { th.muted }, n > 0);
            }
            let field = Rect::from_min_max(pos2(bar.left() + 34., bar.top() + 6.), pos2(up.left() - 14. - cw, bar.bottom() - 6.));
            let res = ui
                .put(
                    field,
                    TextEdit::singleline(&mut self.ed.find.query)
                        .id(field_id)
                        .hint_text(RichText::new("Find on canvas").color(th.faint))
                        .font(font(14., false))
                        .text_color(th.ink)
                        .frame(false)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(2, 4)),
                )
                .on_hover_ui(|ui| theme::tip_ui(ui, "Find on canvas", "Notes, labels, names and frame titles", "Ctrl+F"));
            ux::text_stop(ui, &res);
            if std::mem::take(&mut self.ed.find.focus) {
                res.request_focus();
                if let Some(mut s) = TextEdit::load_state(ui.ctx(), res.id) {
                    let len = self.ed.find.query.chars().count();
                    s.cursor.set_char_range(Some(eframe::egui::text::CCursorRange::two(eframe::egui::text::CCursor::new(0), eframe::egui::text::CCursor::new(len))));
                    s.store(ui.ctx(), res.id);
                }
            }
            self.ed.find.focused = res.has_focus();
            let some = n > 0;
            if Btn::icon("chevron-up").tip("Previous match").key("Shift+Enter").enabled(some).radius(14).sizes(16., 13.).id("find-prev").show(ui, up).clicked() {
                step = Some(true);
            }
            if Btn::icon("chevron-down").tip("Next match").key("Enter").enabled(some).radius(14).sizes(16., 13.).id("find-next").show(ui, down).clicked() {
                step = Some(false);
            }
            if Btn::icon("x").tip("Close find").key("Esc").radius(14).sizes(15., 13.).id("find-close").show(ui, x_btn).clicked() {
                close = true;
            }
        });
        if let Some(back) = step {
            self.find_step(r, back);
        }
        if close {
            self.ed.find.close();
        }
    }
    /// Rings the matches on the board: the current one strongly, the others faintly.
    pub(crate) fn paint_find(&self, p: &Painter, origin: Pos2, pills: &[(Rect, (u64, u64))]) {
        if !self.ed.find.open {
            return;
        }
        let th = t();
        let z = self.z;
        for m in self.find_list() {
            let sr = match m.target {
                Target::Link(a, b) => match pills.iter().find(|(_, l)| *l == (a, b)) {
                    Some((pill, _)) => pill.expand(3.),
                    None => continue,
                },
                Target::Item(_) => Rect::from_min_size(origin + m.ring.min.to_vec2() * z, m.ring.size() * z).expand(6.),
            };
            if !p.clip_rect().intersects(sr) {
                continue;
            }
            let rad = if matches!(m.target, Target::Link(..)) { 255 } else { (12. * z).clamp(5., 18.) as u8 };
            if self.ed.find.current == Some(m.target) {
                let k = motion::fade(p.ctx(), Id::new(("find-ring", format!("{:?}", m.target))), true, 0.18);
                p.rect_stroke(sr.expand(2.), rad.saturating_add(2), Stroke::new(6.0_f32, fade(th.accent, 0.18 * k)), StrokeKind::Middle);
                p.rect_stroke(sr, rad, Stroke::new(2.0_f32, fade(th.accent, k)), StrokeKind::Middle);
            } else {
                p.rect_stroke(sr, rad, Stroke::new(1.2_f32, fade(th.accent, 0.4)), StrokeKind::Middle);
            }
        }
    }
}
